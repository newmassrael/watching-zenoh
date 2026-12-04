// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `framing-refusal-gate`: every `LinkEvent::Lost` the framing loop (`poll_framed`) can return
//! carries a `// REACHED-BY: <test> (<LostCause>)` marker naming a test in the same file that
//! mentions that cause, and a population of zero is a failure.
//!
//! The port of `scripts/lib/framing_refusal_reachability_gate.py`, whose docstring states the
//! class (a guard that cannot fire looks exactly like one that works) and the six checks. No
//! argument is the check, `--selftest` first is the selftest (mutations of the live source), and
//! any other first argument is refused with exit 2, as the script reads its argv; each prints
//! what the script prints, on the same streams, with the same exit codes. A `SystemExit` the
//! script raises (the subject not found, its braces unbalanced) is its message on stderr, exit 1.
//!
//! Deliberate differences:
//!
//! 1. The subject is read from the corpus, not the disk; a subject the corpus does not have is
//!    the `FileNotFoundError` line the script's traceback ends with, on stderr, exit 1, and a
//!    tree the corpus cannot read is `framing-refusal-gate: FAIL -- the tree cannot be read:
//!    <error>`, on stderr, exit 1.
//! 2. A subject that is not UTF-8 is read with replacement characters, where the script dies on
//!    its `UnicodeDecodeError`.
//! 3. Offsets are bytes where the script's are characters; every one is a delimiter's or a line
//!    count's, so no output differs.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::LazyLock;

use wz_corpus::py;
use wz_corpus::pyre::{self, Re};
use wz_corpus::Corpus;

use crate::gate::{Context, Gate, Report};
use crate::text::py_str;

const SUBJECT: &str = "crates/wz-runtime-tokio/src/lib.rs";
const FUNCTION: &str = "poll_framed";

static SIGNATURE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        &format!(r"^\s*(?:pub(?:\([^)]*\))?\s+)?async fn {FUNCTION}\b"),
        pyre::M,
    )
});
static REFUSAL: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"return\s+LinkEvent::Lost\s*\{", pyre::NONE));
static CAUSE: LazyLock<Re> = LazyLock::new(|| Re::new(r"cause:\s*LostCause::(\w+)", pyre::NONE));
static MARKER: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"//\s*REACHED-BY:\s*(\w+)\s*\(\s*(\w+)\s*\)", pyre::NONE));
static FN_NAME: LazyLock<Re> = LazyLock::new(|| Re::new(r"\bfn\s+(\w+)", pyre::NONE));
static MARKER_LINE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\n\s*//\s*REACHED-BY:[^\n]*", pyre::NONE));

/// The index of the brace that closes the block opening at `open`, braces walked one by one.
fn closing_brace(text: &str, open: usize) -> Option<usize> {
    let mut depth = 0i64;
    for (i, b) in text.bytes().enumerate().skip(open) {
        match b {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// The span of `poll_framed`'s body, from its opening brace to its closing one; the `SystemExit`
/// message when it cannot be found.
fn function_body(text: &str) -> Result<(usize, usize), String> {
    let Some(sig) = SIGNATURE.search(text) else {
        return Err(format!(
            "framing-refusal-gate: FAIL -- no `async fn {FUNCTION}` in {SUBJECT}. The subject \
             moved or was renamed; a gate that cannot find its subject must not report green."
        ));
    };
    let Some(open) = text[sig.end()..].find('{').map(|i| sig.end() + i) else {
        return Err("framing-refusal-gate: FAIL -- no body brace after the signature".to_string());
    };
    match closing_brace(text, open) {
        Some(close) => Ok((open, close)),
        None => Err("framing-refusal-gate: FAIL -- unbalanced braces walking the body".to_string()),
    }
}

fn defined_functions(text: &str) -> BTreeSet<&str> {
    FN_NAME.finditer(text).into_iter().map(|m| m.g(1)).collect()
}

/// The source of `fn <name>`, brace-walked, so the last check reads the real body.
fn test_body<'t>(text: &'t str, name: &str) -> Option<&'t str> {
    let found = Re::new(&format!(r"\bfn\s+{}\b", pyre::escape(name)), pyre::NONE).search(text)?;
    let open = text[found.end()..].find('{')? + found.end();
    closing_brace(text, open).map(|close| &text[open..=close])
}

fn newlines(text: &str) -> usize {
    text.matches('\n').count()
}

/// The findings over a subject's text; the `SystemExit` message when its body cannot be read.
fn audit(text: &str) -> Result<Vec<String>, String> {
    let (start, end) = function_body(text)?;
    let body = &text[start..end];
    let known = defined_functions(text);
    let mut failures = Vec::new();
    let sites = REFUSAL.finditer(body);

    // The population guard: a parse that finds nothing is a broken parse, not a clean function.
    if sites.is_empty() {
        failures.push(format!(
            "no `return LinkEvent::Lost` found inside {FUNCTION} -- either the refusals moved or \
             this parse stopped understanding the body. A population of zero is not a pass."
        ));
        return Ok(failures);
    }

    for site in &sites {
        let line_no = newlines(&text[..start]) + newlines(&body[..site.start()]) + 1;
        let actual = CAUSE
            .search(&body[site.end()..])
            .map(|m| m.g(1).to_string());

        // The marker sits on the lines immediately above the `return`.
        let marker = body[..site.start()]
            .rsplitn(5, '\n')
            .take(4)
            .find_map(|line| MARKER.search(line));
        let Some(marker) = marker else {
            failures.push(format!(
                "line {line_no}: a `LinkEvent::Lost` refusal with no `// REACHED-BY: <test> \
                 ({})` marker above it. An unclassified refusal is RED: item 610 was an arm that \
                 looked handled and could not fire.",
                actual.as_deref().unwrap_or("None")
            ));
            continue;
        };
        let (named, declared) = (marker.g(1), marker.g(2));

        if !known.contains(named) {
            failures.push(format!(
                "line {line_no}: marker names `{named}`, which is not a function in this file. A \
                 marker pointing at no test is prose."
            ));
            continue;
        }
        let Some(actual) = actual else {
            failures.push(format!(
                "line {line_no}: refusal has no `LostCause::` to compare the marker against"
            ));
            continue;
        };
        if declared != actual {
            failures.push(format!(
                "line {line_no}: marker declares `{declared}` but the site returns \
                 `LostCause::{actual}`."
            ));
            continue;
        }
        match test_body(text, named) {
            None => failures.push(format!(
                "line {line_no}: could not read the body of `{named}`"
            )),
            Some(tb) if !tb.contains(&format!("LostCause::{actual}")) => failures.push(format!(
                "line {line_no}: `{named}` never mentions `LostCause::{actual}`, so nothing \
                     ties it to the refusal that names it."
            )),
            Some(_) => {}
        }
    }
    Ok(failures)
}

/// The check over a subject's text.
fn check(text: &str) -> Report {
    let failures = match audit(text) {
        Ok(failures) => failures,
        Err(exit) => return Report::refused(exit),
    };
    let mut report = Report::default();
    if !failures.is_empty() {
        report.out("framing-refusal-gate: FAIL");
        for f in &failures {
            report.out(format!("  {f}"));
        }
        report.out(
            "  Every refusal this framing loop can return must name the test that fires it. Add \
             the test and the `// REACHED-BY:` marker, or remove the refusal -- an arm that \
             cannot fire is open-debt 610.",
        );
        report.code = 1;
        return report;
    }
    let refusals = match function_body(text) {
        Ok((start, end)) => REFUSAL.finditer(&text[start..end]).len(),
        Err(exit) => return Report::refused(exit),
    };
    report.out(format!(
        "framing-refusal-gate: pass -- {refusals} refusal(s) in {FUNCTION}, each named by a test \
         that fires it"
    ));
    report
}

/// The mutations of the live source the selftest drives: each a shape the gate must refuse.
fn mutations(text: &str) -> Vec<(&'static str, String)> {
    // M1: a refusal with its marker stripped -- item 610's own shape.
    let unmarked = match MARKER_LINE.search(text) {
        Some(m) => format!("{}{}", &text[..m.start()], &text[m.end()..]),
        None => text.to_string(),
    };
    vec![
        ("unmarked refusal", unmarked),
        // M2: a marker naming a test nobody wrote.
        (
            "marker names a nonexistent test",
            text.replacen(
                "REACHED-BY: a_stream_that_ends_before_the_prefix_loses_the_link",
                "REACHED-BY: no_such_test",
                1,
            ),
        ),
        // M3: a marker whose cause disagrees with the site.
        (
            "marker cause disagrees with the site",
            text.replacen(
                "// REACHED-BY: an_io_error_reading_the_prefix_loses_the_link (OsError)",
                "// REACHED-BY: an_io_error_reading_the_prefix_loses_the_link (PeerClosed)",
                1,
            ),
        ),
        // M4: a new refusal added the way a future round would add one.
        (
            "a newly added refusal",
            text.replacen(
                "                    Ok(n) => {\n                        *offset += n;\n                    }",
                concat!(
                    "                    Ok(n) if n == 999 => {\n",
                    "                        return LinkEvent::Lost {\n",
                    "                            cause: LostCause::OsError,\n",
                    "                        };\n",
                    "                    }\n",
                    "                    Ok(n) => {\n                        *offset += n;\n                    }",
                ),
                1,
            ),
        ),
        // M5: the subject renamed -- the population guard.
        (
            "subject renamed away",
            text.replace("async fn poll_framed", "async fn poll_framed_renamed"),
        ),
    ]
}

/// The selftest over the live source's text.
fn selftest_over(text: &str) -> Report {
    match audit(text) {
        Err(exit) => return Report::refused(exit),
        Ok(found) if !found.is_empty() => {
            let mut report = Report {
                code: 1,
                ..Report::default()
            };
            report.out("framing-refusal-gate selftest: FAIL -- the live source is already red");
            return report;
        }
        Ok(_) => {}
    }
    let mut report = Report::default();
    for (name, mutated) in mutations(text) {
        if mutated == text {
            report.out(format!(
                "framing-refusal-gate selftest: FAIL -- mutation {} changed nothing (dead probe)",
                py_quoted(name)
            ));
            report.code = 1;
            continue;
        }
        let red = match audit(&mutated) {
            Ok(found) => !found.is_empty(),
            Err(_) => true,
        };
        if red {
            report.out(format!(
                "framing-refusal-gate selftest: mutation {} -> RED (correct)",
                py_quoted(name)
            ));
        } else {
            report.out(format!(
                "framing-refusal-gate selftest: FAIL -- mutation {} passed the gate",
                py_quoted(name)
            ));
            report.code = 1;
        }
    }
    report
}

/// `'<name>'`, as the script's f-string writes it (quotes, not a repr).
fn py_quoted(name: &str) -> String {
    format!("'{name}'")
}

/// The subject's text from the tree, or the report the script ends with when it has none.
fn subject(cx: &Context) -> Result<String, Report> {
    let missing = || {
        Report::refused(format!(
            "FileNotFoundError: [Errno 2] No such file or directory: {}",
            py_str(&cx.root().join(SUBJECT).display().to_string())
        ))
    };
    let corpus = cx.corpus().map_err(|e| {
        Report::refused(format!(
            "framing-refusal-gate: FAIL -- the tree cannot be read: {e}"
        ))
    })?;
    subject_in(corpus, cx.root()).ok_or_else(missing)?
}

fn subject_in(corpus: &Corpus, root: &Path) -> Option<Result<String, Report>> {
    let file = corpus.file(SUBJECT)?;
    Some(match file.text() {
        Ok(text) => Ok(py::universal_newlines(text)),
        Err(e) => Err(Report::refused(format!(
            "framing-refusal-gate: FAIL -- cannot read {}: {e}",
            root.join(SUBJECT).display()
        ))),
    })
}

/// The gate.
pub struct FramingRefusalReachabilityGate;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &FramingRefusalReachabilityGate;

impl Gate for FramingRefusalReachabilityGate {
    fn python(&self) -> &'static str {
        "scripts/lib/framing_refusal_reachability_gate.py"
    }

    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    fn check(&self, cx: &Context) -> Report {
        match subject(cx) {
            Ok(text) => check(&text),
            Err(report) => report,
        }
    }

    fn selftest(&self, cx: &Context) -> Report {
        match subject(cx) {
            Ok(text) => selftest_over(&text),
            Err(report) => report,
        }
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match argv.first().map(String::as_str) {
            Some("--selftest") => self.selftest(cx),
            Some(other) => {
                let mut report = Report {
                    code: 2,
                    ..Report::default()
                };
                report.err(format!(
                    "framing-refusal-gate: unknown argument {}",
                    py_str(other)
                ));
                report
            }
            None => self.check(cx),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The live subject's shape: a refusal per arm, each under its marker, and the tests the
    /// markers name.
    const SOURCE: &str = concat!(
        "#[cfg(feature = \"transport-link-tcp\")]\n",
        "pub(crate) async fn poll_framed<S>(src: &mut S, offset: &mut usize) -> LinkEvent\n",
        "where\n",
        "    S: Read,\n",
        "{\n",
        "    loop {\n",
        "        match src.read().await {\n",
        "            Ok(0) => {\n",
        "                // REACHED-BY: a_stream_that_ends_before_the_prefix_loses_the_link (PeerClosed)\n",
        "                return LinkEvent::Lost {\n",
        "                    cause: LostCause::PeerClosed,\n",
        "                };\n",
        "            }\n",
        "            Err(error) => {\n",
        "                // A comment between the marker and its site.\n",
        "                // REACHED-BY: an_io_error_reading_the_prefix_loses_the_link (OsError)\n",
        "                return LinkEvent::Lost {\n",
        "                    cause: LostCause::OsError,\n",
        "                };\n",
        "            }\n",
        "            _ => {}\n",
        "        }\n",
        "        let label = \"{ a brace in a string }\";\n",
        "        match src.read().await {\n",
        "                    Ok(n) => {\n",
        "                        *offset += n;\n",
        "                    }\n",
        "        }\n",
        "    }\n",
        "}\n",
        "\n",
        "#[test]\n",
        "fn a_stream_that_ends_before_the_prefix_loses_the_link() {\n",
        "    assert_eq!(lost(), LostCause::PeerClosed);\n",
        "}\n",
        "\n",
        "#[test]\n",
        "fn an_io_error_reading_the_prefix_loses_the_link() {\n",
        "    assert!(matches!(lost(), LostCause::OsError));\n",
        "}\n",
    );

    fn line_of(text: &str, needle: &str) -> usize {
        newlines(&text[..text.find(needle).expect("the needle")]) + 1
    }

    fn red(name: &str) {
        let all = mutations(SOURCE);
        let (_, mutated) = all.iter().find(|(n, _)| *n == name).expect("a mutation");
        assert_ne!(mutated, SOURCE, "{name} changed nothing");
        let found = audit(mutated).unwrap_or_else(|exit| vec![exit]);
        assert!(!found.is_empty(), "{name} passed the gate");
    }

    #[test]
    fn the_fixture_passes_and_counts_its_refusals() {
        assert_eq!(audit(SOURCE), Ok(Vec::new()));
        let report = check(SOURCE);
        assert_eq!((report.code, report.stderr.as_str()), (0, ""));
        assert_eq!(
            report.stdout,
            "framing-refusal-gate: pass -- 2 refusal(s) in poll_framed, each named by a test \
             that fires it\n"
        );
    }

    #[test]
    fn unmarked_refusal() {
        red("unmarked refusal");
        let mutated = &mutations(SOURCE)[0].1;
        let line = line_of(mutated, "return LinkEvent::Lost");
        assert_eq!(
            audit(mutated).expect("a body"),
            [format!(
                "line {line}: a `LinkEvent::Lost` refusal with no `// REACHED-BY: <test> \
                 (PeerClosed)` marker above it. An unclassified refusal is RED: item 610 was an \
                 arm that looked handled and could not fire."
            )]
        );
    }

    #[test]
    fn marker_names_a_nonexistent_test() {
        red("marker names a nonexistent test");
    }

    #[test]
    fn marker_cause_disagrees_with_the_site() {
        red("marker cause disagrees with the site");
        let mutated = &mutations(SOURCE)[2].1;
        let line = line_of(
            mutated,
            "return LinkEvent::Lost {\n                    cause: LostCause::OsError",
        );
        let report = check(mutated);
        assert_eq!(report.code, 1);
        assert_eq!(
            report.stdout,
            format!(
                "framing-refusal-gate: FAIL\n  line {line}: marker declares `PeerClosed` but the \
                 site returns `LostCause::OsError`.\n  Every refusal this framing loop can return \
                 must name the test that fires it. Add the test and the `// REACHED-BY:` marker, \
                 or remove the refusal -- an arm that cannot fire is open-debt 610.\n"
            )
        );
    }

    #[test]
    fn a_newly_added_refusal() {
        red("a newly added refusal");
    }

    #[test]
    fn subject_renamed_away() {
        red("subject renamed away");
        let report = check(&mutations(SOURCE)[4].1);
        assert_eq!((report.code, report.stdout.as_str()), (1, ""));
        assert_eq!(
            report.stderr,
            "framing-refusal-gate: FAIL -- no `async fn poll_framed` in \
             crates/wz-runtime-tokio/src/lib.rs. The subject moved or was renamed; a gate that \
             cannot find its subject must not report green.\n"
        );
    }

    #[test]
    fn the_selftest_reports_every_mutation_red() {
        let report = selftest_over(SOURCE);
        assert_eq!(report.code, 0, "{}", report.stdout);
        assert_eq!(
            report.stdout,
            concat!(
                "framing-refusal-gate selftest: mutation 'unmarked refusal' -> RED (correct)\n",
                "framing-refusal-gate selftest: mutation 'marker names a nonexistent test' -> RED (correct)\n",
                "framing-refusal-gate selftest: mutation 'marker cause disagrees with the site' -> RED (correct)\n",
                "framing-refusal-gate selftest: mutation 'a newly added refusal' -> RED (correct)\n",
                "framing-refusal-gate selftest: mutation 'subject renamed away' -> RED (correct)\n",
            )
        );
        let dead = SOURCE.replace("*offset += n;", "*offset += 1;");
        let report = selftest_over(&dead);
        assert_eq!(report.code, 1);
        assert!(report.stdout.contains(
            "framing-refusal-gate selftest: FAIL -- mutation 'a newly added refusal' changed \
             nothing (dead probe)\n"
        ));
    }

    #[test]
    fn a_computed_cause_is_read_from_the_next_site_or_missing() {
        // The site's cause is the next `cause: LostCause::X` after it, which for a computed
        // cause is the following site's, and for the last site nothing.
        let computed = SOURCE.replace(
            "cause: LostCause::OsError,",
            "cause: crate::lost_of_io(&error),",
        );
        let line = line_of(
            &computed,
            "return LinkEvent::Lost {\n                    cause: crate",
        );
        assert_eq!(
            audit(&computed).expect("a body"),
            [format!(
                "line {line}: refusal has no `LostCause::` to compare the marker against"
            )]
        );
        let live = selftest_over(&computed);
        assert_eq!(live.code, 1);
        assert_eq!(
            live.stdout,
            "framing-refusal-gate selftest: FAIL -- the live source is already red\n"
        );
        let silent = SOURCE.replace("assert!(matches!(lost(), LostCause::OsError));", "");
        let line = line_of(
            &silent,
            "return LinkEvent::Lost {\n                    cause: LostCause::OsError",
        );
        assert_eq!(
            audit(&silent).expect("a body"),
            [format!(
                "line {line}: `an_io_error_reading_the_prefix_loses_the_link` never mentions \
                 `LostCause::OsError`, so nothing ties it to the refusal that names it."
            )]
        );
        let none = SOURCE.replace("return LinkEvent::Lost", "return LinkEvent::Gone");
        assert_eq!(audit(&none).expect("a body").len(), 1);
        assert_eq!(
            function_body("async fn poll_framed() {"),
            Err("framing-refusal-gate: FAIL -- unbalanced braces walking the body".to_string())
        );
    }

    #[test]
    fn the_argv_is_read_as_the_script_reads_it() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let gate = FramingRefusalReachabilityGate;
        let other = gate.main(&cx, &["--check".to_string()]);
        assert_eq!(other.code, 2);
        assert_eq!(
            other.stderr,
            "framing-refusal-gate: unknown argument '--check'\n"
        );
        let check = gate.main(&cx, &[]);
        assert_eq!(check.code, 1);
        assert!(check
            .stderr
            .starts_with("framing-refusal-gate: FAIL -- the tree cannot be read: "));
        let corpus = Corpus::in_memory([("crates/other.rs", "")]);
        assert!(subject_in(&corpus, Path::new("/r")).is_none());
        let corpus = Corpus::in_memory([(SUBJECT, SOURCE)]);
        let text = subject_in(&corpus, Path::new("/r"))
            .expect("the subject")
            .expect("its text");
        assert_eq!(check_text_code(&text), 0);
    }

    fn check_text_code(text: &str) -> u8 {
        check(text).code
    }
}
