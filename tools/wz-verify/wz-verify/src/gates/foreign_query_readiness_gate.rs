// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `foreign-query-readiness`: a foreign one-shot query is asked once, its declaration known.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! foreign_query_readiness_gate`. It is the port of the script of the same name, whose output it
//! gave byte for byte; that script is deleted, and the rule is this file's. It runs its selftest
//! when `--selftest` appears anywhere in its arguments and the check otherwise, whatever else they
//! hold.
//!
//! # The rule
//!
//! A foreign declarer prints its readiness line before the call that declares, so a querier that
//! dials the router separately can arrive first, get no reply and exit, and a test that believes
//! that result reads a lost race as a routing failure. A test that asks again until one query is
//! answered hides the lost ones, whatever lost them, so a retry is refused as well. The population
//! is every tracked integration test that resolves both a foreign declarer binary and a foreign
//! querier binary, read from the resolver call sites; every spawn of the querier must come once the
//! declaration is known, and the form found is printed per file: the router was asked first, by
//! `until_queryable(...)` earlier in the same function, whether it holds the declaration, or the
//! spawn is handed to `ask_once(...)`, whose first argument says how it is known, or that the missing
//! reply is what the test looks for. A function that spawns the querier for others passes when each
//! of its callers in the file asked. A spawn in a `for <v> in 1..=<N>` loop fails, whatever was
//! asked before it. An empty population is a failure.
//!
//! # Differences from the script
//! 1. The population is the corpus's files the pathspecs of `test_sources.tracked_pathspecs`
//!    match (tracked, and untracked but not ignored), where the script lists the tracked ones
//!    (`git ls-files`); the two readings differ only on an untracked file.
//! 2. The selftest reads each fixture from memory, where the script writes it to a temporary
//!    file and reads it back.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use wz_corpus::py;
use wz_corpus::pyre::{self, Re};
use wz_corpus::Corpus;

use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::pylib::test_sources;
use crate::text::fnmatch;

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

const DECLARER_BINS: [&str; 2] = ["z_queryable", "z_storage"];
const QUERIER_BINS: [&str; 2] = ["z_get", "z_querier"];

static BIND_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#"\blet\s+(?P<var>[A-Za-z_][A-Za-z0-9_]*)\s*=\s*[A-Za-z_][A-Za-z0-9_]*_binary\(\s*"(?P<bin>[a-z0-9_]+)""#,
        pyre::NONE,
    )
});
static RETRY_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\bfor\s+[A-Za-z_][A-Za-z0-9_]*\s+in\s+1\.\.=", pyre::NONE));
/// The call that spawns a querier once and states why its one query is answerable.
const HELPER: &str = "ask_once(";
/// The wait that ends when the router itself says it routes a query on the key.
const ROUTER_KNOWS: &str = "until_queryable(";
static STRING_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r##"r#*"(?:[^"]|"(?!#))*"#*|"(?:\\.|[^"\\])*""##, pyre::NONE));
static FN_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^\s*(?:pub\s+)?(?:async\s+)?fn\s+([A-Za-z_][A-Za-z0-9_]*)",
        pyre::NONE,
    )
});
static IDENT_RE: LazyLock<Re> = LazyLock::new(|| Re::new(r"[A-Za-z_][A-Za-z0-9_]*", pyre::NONE));
static SPAWN_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\.arg\(\s*&?([A-Za-z_][A-Za-z0-9_]*)\s*\)", pyre::NONE));

/// The integration tests the pathspecs of `test_sources::tracked_pathspecs` name, in the order
/// `git ls-files` gives; a pathspec's `*` crosses `/`, as git reads it.
fn tracked_tests(corpus: &Corpus) -> Vec<String> {
    let specs = test_sources::tracked_pathspecs("wz-integration-tests");
    let mut out: Vec<String> = corpus
        .files_in(&["crates/wz-integration-tests/tests/**/*.rs"])
        .map(|f| f.path())
        .filter(|p| specs.iter().any(|spec| fnmatch(spec, p)))
        .map(str::to_string)
        .collect();
    out.sort();
    out
}

/// The line with string literals and a trailing `//` comment removed.
fn code_only(line: &str) -> String {
    let mut line = STRING_RE.sub_str(line, "\"\"");
    if let Some(cut) = line.find("//") {
        line.truncate(cut);
    }
    line
}

/// The last line of the brace block opened on line `i`, counted over `code_only`.
fn block_end(lines: &[&str], i: usize) -> Option<usize> {
    let mut depth: i64 = 0;
    let mut opened = false;
    for (j, line) in lines.iter().enumerate().skip(i) {
        let code = code_only(line);
        let opens = code.matches('{').count();
        depth += opens as i64 - code.matches('}').count() as i64;
        if opens > 0 {
            opened = true;
        }
        if opened && depth <= 0 {
            return Some(j);
        }
    }
    None
}

/// Line ranges (0-based, inclusive) covered by a `for x in 1..=N` block.
fn retry_spans(lines: &[&str]) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if RETRY_RE.search(line).is_none() {
            continue;
        }
        spans.push((i, block_end(lines, i).unwrap_or(lines.len() - 1)));
    }
    spans
}

/// Name of the `fn` the given line sits in, by scanning upward.
fn enclosing_fn<'t>(lines: &[&'t str], index: usize) -> Option<&'t str> {
    lines[..=index]
        .iter()
        .rev()
        .find_map(|line| FN_RE.match_(line).map(|m| m.g(1)))
}

/// What each `ask_once(...)` call reaches: the identifiers it names and its
/// own line span.
fn helper_calls(lines: &[&str]) -> (BTreeSet<String>, Vec<(usize, usize)>) {
    let mut named = BTreeSet::new();
    let mut spans = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if !code_only(line).contains(HELPER) {
            continue;
        }
        let mut depth: i64 = 0;
        let mut opened = false;
        for (j, line) in lines.iter().enumerate().skip(i) {
            let code = code_only(line);
            let opens = code.matches('(').count();
            depth += opens as i64 - code.matches(')').count() as i64;
            if opens > 0 {
                opened = true;
                named.extend(IDENT_RE.findall(&code));
            }
            if opened && depth <= 0 {
                spans.push((i, j));
                break;
            }
        }
    }
    (named, spans)
}

/// Whether the function line `i` sits in asked the router, on an earlier line, for the declaration.
fn router_asked(lines: &[&str], i: usize) -> bool {
    let scope = enclosing_fn(lines, i);
    scope.is_some()
        && (0..i)
            .any(|j| code_only(lines[j]).contains(ROUTER_KNOWS) && enclosing_fn(lines, j) == scope)
}

/// Whether `name` is called in the file, and each call of it by a function that asked the router.
fn each_caller_asked(lines: &[&str], name: &str) -> bool {
    let call = Re::new(&format!(r"\b{}\s*\(", pyre::escape(name)), pyre::NONE);
    let mut callers = (0..lines.len())
        .filter(|&i| {
            FN_RE.match_(lines[i]).is_none() && call.search(&code_only(lines[i])).is_some()
        })
        .peekable();
    callers.peek().is_some() && callers.all(|i| router_asked(lines, i))
}

/// (in the population, the 1-based lines of the offending spawns, the verdict word).
fn audit(text: &str) -> (bool, Vec<usize>, &'static str) {
    let lines = py::splitlines(text);
    let mut declarers: BTreeSet<(Option<&str>, &str)> = BTreeSet::new();
    let mut queriers: BTreeSet<(Option<&str>, &str)> = BTreeSet::new();
    for m in BIND_RE.finditer(text) {
        let line_no = text[..m.start()].matches('\n').count();
        let scope = enclosing_fn(&lines, line_no.min(lines.len().saturating_sub(1)));
        let (var, bin) = (m.g(1), m.g(2));
        if DECLARER_BINS.contains(&bin) {
            declarers.insert((scope, var));
        }
        if QUERIER_BINS.contains(&bin) {
            queriers.insert((scope, var));
        }
    }
    if declarers.is_empty() || queriers.is_empty() {
        return (false, Vec::new(), "-");
    }
    let verdict = if lines.iter().any(|line| code_only(line).contains(HELPER)) {
        "asked once"
    } else if lines
        .iter()
        .any(|line| code_only(line).contains(ROUTER_KNOWS))
    {
        "router asked"
    } else {
        "inline"
    };
    let retries = retry_spans(&lines);
    let (helper_named, spans) = helper_calls(&lines);
    let mut offenders = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let Some(m) = SPAWN_RE.search(line) else {
            continue;
        };
        let scope = enclosing_fn(&lines, i);
        let var = m.g(1);
        if !queriers.contains(&(scope, var)) && !QUERIER_BINS.contains(&var) {
            continue;
        }
        if retries.iter().any(|(lo, hi)| *lo <= i && i <= *hi) {
            offenders.push(i + 1);
            continue;
        }
        if spans.iter().any(|(lo, hi)| *lo <= i && i <= *hi) {
            continue;
        }
        if scope.is_some_and(|s| helper_named.contains(s)) {
            continue;
        }
        if router_asked(&lines, i) || scope.is_some_and(|s| each_caller_asked(&lines, s)) {
            continue;
        }
        offenders.push(i + 1);
    }
    (true, offenders, verdict)
}

/// The fixtures: name, whether a finding is wanted, the source.
const SELFTEST: [(&str, bool, &str); 13] = [
    (
        "plain one-shot",
        true,
        r#"
fn t() {
    let z_queryable = zenoh_core_example_binary("z_queryable");
    let z_get = zenoh_core_example_binary("z_get");
    let c = Command::new("stdbuf").arg(&z_get).spawn();
}
"#,
    ),
    (
        "asked once through the shared helper, inline closure",
        false,
        r#"
fn t() {
    let z_queryable = zenoh_core_example_binary("z_queryable");
    let z_get = zenoh_core_example_binary("z_get");
    let r = ask_once("the router holds it", N, B, || {
        let c = Command::new("stdbuf").arg(&z_get).spawn();
        (c, out)
    });
}
"#,
    ),
    (
        "asked once through the shared helper, named factory",
        false,
        r#"
fn spawn_zget(z_get: &Path) -> (ChildGuard, File) {
    let c = Command::new("stdbuf").arg(z_get).spawn();
    (c, out)
}
fn t() {
    let z_queryable = zenoh_core_example_binary("z_queryable");
    let z_get = zenoh_core_example_binary("z_get");
    let r = ask_once("the router holds it", N, B, || spawn_zget(&z_get));
}
"#,
    ),
    (
        "a DOC COMMENT naming the helper is not a call to it",
        true,
        r#"
/// See `ask_once(...)` for why the declaration is known first.
fn spawn_zget(z_get: &Path) -> (ChildGuard, File) {
    let c = Command::new("stdbuf").arg(z_get).spawn();
    (c, out)
}
fn t() {
    let z_queryable = zenoh_core_example_binary("z_queryable");
    let z_get = zenoh_core_example_binary("z_get");
    let (c, r) = spawn_zget(&z_get);
}
"#,
    ),
    (
        "a loop that ended before the spawn does not hold the declaration",
        true,
        r#"
fn t() {
    let z_queryable = zenoh_core_example_binary("z_queryable");
    let z_get = zenoh_core_example_binary("z_get");
    for attempt in 1..=ATTEMPTS {
        let q = spawn_queryable();
    }
    panic!("gave up after {ATTEMPTS} attempts");
    let c = Command::new("stdbuf").arg(&z_get).spawn();
}
"#,
    ),
    (
        "asked again until answered, though the router was asked",
        true,
        r#"
fn t() {
    let z_queryable = zenoh_core_example_binary("z_queryable");
    let z_get = zenoh_core_example_binary("z_get");
    until_queryable(&endpoint, key, &mut [&mut router]);
    for attempt in 1..=ATTEMPTS {
        let c = Command::new("stdbuf").arg(&z_get).spawn();
    }
}
"#,
    ),
    (
        "a brace inside a format string does not extend a retry span over a later spawn",
        false,
        r#"
fn t() {
    let z_queryable = zenoh_core_example_binary("z_queryable");
    let z_get = zenoh_core_example_binary("z_get");
    until_queryable(&endpoint, key, &mut [&mut router]);
    for attempt in 1..=ATTEMPTS {
        let q = spawn_queryable("{");
    }
    let c = Command::new("stdbuf").arg(&z_get).spawn();
}
"#,
    ),
    (
        "a name rebound to a NON-querier binary is not a querier spawn",
        false,
        r#"
fn t() {
    let z_queryable = zenoh_core_example_binary("z_queryable");
    let z_get = zenoh_core_example_binary("z_get");
    let r = ask_once("the router holds it", N, B, || {
        let c = Command::new("stdbuf").arg(&z_get).spawn();
        (c, out)
    });
}
fn other() {
    let dropin = dropin_binary("z_sub", dir);
    let c = Command::new("stdbuf").arg(&dropin).spawn();
}
"#,
    ),
    (
        "no declarer means no window, so the file is out of the population",
        false,
        r#"
fn t() {
    let z_get = zenoh_core_example_binary("z_get");
    let c = Command::new("stdbuf").arg(&z_get).spawn();
}
"#,
    ),
    (
        "asked once after the router said it holds the declaration",
        false,
        r#"
fn t() {
    let z_queryable = zenoh_core_example_binary("z_queryable");
    let z_get = zenoh_core_example_binary("z_get");
    until_queryable(&endpoint, key, &mut [&mut router]);
    let c = Command::new("stdbuf").arg(&z_get).spawn();
}
"#,
    ),
    (
        "the router asked after the query",
        true,
        r#"
fn t() {
    let z_queryable = zenoh_core_example_binary("z_queryable");
    let z_get = zenoh_core_example_binary("z_get");
    let c = Command::new("stdbuf").arg(&z_get).spawn();
    until_queryable(&endpoint, key, &mut [&mut router]);
}
"#,
    ),
    (
        "a named factory each caller of which asked the router",
        false,
        r#"
fn get(z_get: &Path) -> String {
    let c = Command::new("stdbuf").arg(z_get).spawn();
}
fn t() {
    let z_queryable = zenoh_core_example_binary("z_queryable");
    let z_get = zenoh_core_example_binary("z_get");
    until_queryable(&endpoint, key, &mut [&mut router]);
    get(&z_get);
}
"#,
    ),
    (
        "a named factory one caller of which did not ask the router",
        true,
        r#"
fn get(z_get: &Path) -> String {
    let c = Command::new("stdbuf").arg(z_get).spawn();
}
fn t() {
    let z_queryable = zenoh_core_example_binary("z_queryable");
    let z_get = zenoh_core_example_binary("z_get");
    until_queryable(&endpoint, key, &mut [&mut router]);
    get(&z_get);
}
fn u() {
    let z_get = zenoh_core_example_binary("z_get");
    get(&z_get);
}
"#,
    ),
];

/// The selftest: its stdout lines and its failure count.
fn selftest_lines() -> (Vec<String>, usize) {
    let mut out = Vec::new();
    let mut failures = 0;
    for (name, want_fail, src) in SELFTEST {
        let (in_pop, offenders, _) = audit(src);
        let got_fail = !offenders.is_empty();
        let shown = py::py_repr_str(name);
        if !in_pop && want_fail {
            out.push(format!(
                "  FAIL selftest {shown}: fixture fell out of the population"
            ));
            failures += 1;
            continue;
        }
        if got_fail != want_fail {
            out.push(format!(
                "  FAIL selftest {shown}: expected {}, got {} finding(s)",
                if want_fail { "a finding" } else { "no finding" },
                offenders.len()
            ));
            failures += 1;
        } else {
            out.push(format!("  ok   selftest {shown}"));
        }
    }
    (out, failures)
}

/// The check over `corpus`.
fn run(corpus: &Corpus) -> Report {
    let mut population: Vec<(String, Vec<usize>, &'static str)> = Vec::new();
    for path in tracked_tests(corpus) {
        let text = match corpus.read(&path) {
            Ok(Some(bytes)) => py::decode_replace(bytes),
            Ok(None) => continue,
            Err(e) => return Report::refused(format!("foreign-query-readiness: {path}: {e}")),
        };
        let (in_pop, offenders, verdict) = audit(&text);
        if in_pop {
            population.push((path, offenders, verdict));
        }
    }
    let mut report = Report::default();
    if population.is_empty() {
        report.err(
            "foreign-query-readiness: FAIL - the derived population is EMPTY. \
             No tracked integration test resolves both a foreign declarer and a \
             foreign querier, so either the resolver names moved or this gate \
             lost its subject. A population of zero must not report green.",
        );
        report.code = 1;
        return report;
    }
    report.out(format!(
        "foreign-query-readiness: {} file(s) in the derived population",
        population.len()
    ));
    population.sort_by(|a, b| a.0.split('/').cmp(b.0.split('/')));
    let mut failed = 0;
    for (rel, offenders, verdict) in &population {
        if offenders.is_empty() {
            report.out(format!("  ok   {rel} [{verdict}]"));
            continue;
        }
        failed += 1;
        report.out(format!(
            "  FAIL {rel} - {} querier spawn(s) not asked once behind a known declaration",
            offenders.len()
        ));
        for line_no in offenders {
            report.out(format!("        {rel}:{line_no}"));
        }
    }
    if failed > 0 {
        report.err(format!(
            "\nforeign-query-readiness: FAIL - {failed} file(s) spawn a foreign \
             querier before its declaration is known, or ask again until answered.\n\
             A foreign one-shot that arrives before the declaration it queries \
             is finalized against an empty route and exits with no reply, and a \
             retry hides every query lost for another reason.\n\
             Wait with `until_queryable(...)` until the router holds the \
             queryable, then ask once. Where the declaration is known another \
             way, or a missing reply is what the test looks for, say so to \
             `ask_once(...)`."
        ));
        report.code = 1;
        return report;
    }
    report.out(
        "foreign-query-readiness: ok - every foreign querier asks once behind a known declaration",
    );
    report
}

/// The gate.
pub struct ForeignQueryReadiness;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &ForeignQueryReadiness;

impl Gate for ForeignQueryReadiness {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify foreign_query_readiness_gate")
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

    /// `--selftest` anywhere runs the selftest; every other argv is the check.
    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        if argv.iter().any(|a| a == "--selftest") {
            return self.selftest(cx);
        }
        self.check(cx)
    }

    fn check(&self, cx: &Context) -> Report {
        match cx.corpus() {
            Ok(corpus) => run(corpus),
            Err(e) => Report::refused(format!("foreign-query-readiness: {e}")),
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        let (lines, failures) = selftest_lines();
        let mut report = Report::default();
        for line in &lines {
            report.out(line);
        }
        if failures > 0 {
            report.err(format!(
                "foreign-query-readiness: SELFTEST FAILED ({failures})"
            ));
            report.code = 1;
            return report;
        }
        report.out(format!(
            "foreign-query-readiness: selftest ok ({} fixture(s))",
            SELFTEST.len()
        ));
        report
    }
}

#[cfg(test)]
mod tests {
    use super::{audit, code_only, run, selftest_lines, SELFTEST};
    use wz_corpus::Corpus;

    /// The source of the fixture named `name`.
    fn fixture(name: &str) -> &'static str {
        SELFTEST
            .iter()
            .find(|(named, _, _)| *named == name)
            .unwrap_or_else(|| panic!("no fixture is named {name:?}"))
            .2
    }

    const ONE_SHOT: &str = "plain one-shot";
    const ASKED_ONCE: &str = "asked once through the shared helper, inline closure";
    const NO_DECLARER: &str = "no declarer means no window, so the file is out of the population";

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "foreign_query_readiness_gate");
    }

    #[test]
    fn foreign_query_readiness_judges_every_fixture_as_the_script_does() {
        let (lines, failures) = selftest_lines();
        assert_eq!(failures, 0, "{lines:?}");
        assert_eq!(lines.len(), SELFTEST.len());
        assert_eq!(lines[0], "  ok   selftest 'plain one-shot'");
    }

    #[test]
    fn foreign_query_readiness_names_the_offending_line_and_the_form() {
        assert_eq!(audit(fixture(ONE_SHOT)), (true, vec![5], "inline"));
        assert_eq!(audit(fixture(ASKED_ONCE)), (true, vec![], "asked once"));
        assert_eq!(audit(fixture(NO_DECLARER)), (false, vec![], "-"));
    }

    #[test]
    fn foreign_query_readiness_blanks_strings_and_line_comments() {
        assert_eq!(code_only(r#"panic!("{x} // y"); // z"#), r#"panic!(""); "#);
        assert_eq!(code_only(r##"let a = r#"q"#;"##), r#"let a = "";"#);
    }

    #[test]
    fn foreign_query_readiness_reads_the_integration_tests_and_refuses_none() {
        let corpus = Corpus::in_memory([
            (
                "crates/wz-integration-tests/tests/b.rs",
                fixture(ASKED_ONCE),
            ),
            ("crates/wz-integration-tests/tests/a.rs", fixture(ONE_SHOT)),
            ("crates/other/tests/c.rs", fixture(ONE_SHOT)),
        ]);
        let report = run(&corpus);
        assert_eq!(report.code, 1);
        assert_eq!(
            report.stdout,
            "foreign-query-readiness: 2 file(s) in the derived population\n  \
             FAIL crates/wz-integration-tests/tests/a.rs - 1 querier spawn(s) not asked once behind a \
             known declaration\n        \
             crates/wz-integration-tests/tests/a.rs:5\n  \
             ok   crates/wz-integration-tests/tests/b.rs [asked once]\n"
        );
        assert!(report
            .stderr
            .starts_with("\nforeign-query-readiness: FAIL - 1 file(s)"));
        let empty = Corpus::in_memory([(
            "crates/wz-integration-tests/tests/a.rs",
            fixture(NO_DECLARER),
        )]);
        let report = run(&empty);
        assert_eq!(report.code, 1);
        assert!(report.stderr.contains("the derived population is EMPTY"));
    }
}
