// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `bounded-output-parity`: every bounded read says what its ceiling cost.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh bounded_output_parity`.
//! It is the port of the script of the same name, whose output it gave byte for byte; that script
//! is deleted, and the rule is this file's. Each row's note says which document its door emits.
//!
//! # The rule
//!
//! Every bounded read says what its ceiling cost. Every entry point whose body builds a bounded
//! dissection (`from_capture_bounded`, `from_capture_declaring_bounded`) is a row of [`DOORS`],
//! read from the code and not from a naming convention; every row names a door that still exists
//! and a test that exists and asserts on `dropped_by_limits`; and every emitter a bounded door
//! writes through ([`EMITTERS`]) renders that group. That the counters are correct is the pinned
//! tests' question, not this gate's.
//!
//! # Differences from the script
//!
//! 1. A source the script reads that is not in the tree ends the script with a Python traceback
//!    (`read_text` raises); the port prints the traceback's last line, the `FileNotFoundError`,
//!    on stderr, with the same exit code 1.
//! 2. A source is read as UTF-8 with an invalid sequence replaced, where `read_text` raises.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use wz_corpus::py;
use wz_corpus::pyre::{self, Re};
use wz_corpus::Corpus;

use crate::gate::{Context, Gate, Origin, Reads, Report};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[
        "crates/wz-analyze/src/lib.rs",
        "crates/wz-capi-dissect/src/lib.rs",
        "crates/wz-capi-dissect/src/tests/session_table.rs",
        "crates/wz-capi-dissect/src/tests/transfers.rs",
        "crates/wz-capture/src/census_json.rs",
        "crates/wz-capture/src/fields_json.rs",
        "crates/wz-capture/src/report.rs",
        "crates/wz-capture/src/session_table_json.rs",
        "crates/wz-capture/src/transfers_json.rs",
    ],
    env: &[],
    outside: &["the location of the tree"],
};

const CAPI: &str = "crates/wz-capi-dissect/src/lib.rs";
const CLI: &str = "crates/wz-analyze/src/lib.rs";
const CAPTURE_REPORT: &str = "crates/wz-capture/src/report.rs";
const CAPTURE_CENSUS: &str = "crates/wz-capture/src/census_json.rs";
const CAPTURE_FIELDS: &str = "crates/wz-capture/src/fields_json.rs";
const CAPTURE_SESSIONS: &str = "crates/wz-capture/src/session_table_json.rs";
const CAPI_SESSION_TESTS: &str = "crates/wz-capi-dissect/src/tests/session_table.rs";
const CAPI_TRANSFER_TESTS: &str = "crates/wz-capi-dissect/src/tests/transfers.rs";
const CAPTURE_TRANSFERS: &str = "crates/wz-capture/src/transfers_json.rs";

/// The group every bounded read's document must carry.
pub const GROUP: &str = "dropped_by_limits";
/// The group's key as the script spells it, backslashes included: the key inside an escaped
/// string of Rust source.
pub const GROUP_KEY: &str = r#"\"dropped_by_limits\""#;

/// The same key written through a document writer: `out.key("dropped_by_limits")`.
static GROUP_WRITER_KEY: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#"\.key\(\s*"dropped_by_limits"\s*\)"#, pyre::NONE));

/// The constructors that build a dissection under caps.
pub const BOUNDED_CTORS: [&str; 2] = ["from_capture_bounded", "from_capture_declaring_bounded"];

/// Door -> (the file holding its test, the test's name). The script's note of each row says
/// which document the door emits.
pub const DOORS: &[(&str, &str, &str)] = &[
    (
        "wz_dissect_pcap_summary_bounded",
        CAPI,
        "the_bounded_door_reports_a_bound_that_bit",
    ),
    (
        "wz_dissect_pcap_census_bounded",
        CAPI,
        "the_census_reports_what_its_caps_cost",
    ),
    (
        "wz_dissect_pcap_census_where_limited",
        CAPI,
        "a_narrowed_census_can_be_bounded_and_says_what_the_bound_cost",
    ),
    (
        "wz_dissect_pcap_fields_limited",
        CAPI,
        "the_field_layer_can_be_bounded_and_says_what_the_bound_cost",
    ),
    (
        "wz_dissect_pcap_fields_where_limited",
        CAPI,
        "a_narrowed_field_document_can_be_bounded_and_says_what_the_bound_cost",
    ),
    (
        "wz_dissect_pcap_session_table_keyed",
        CAPI_SESSION_TESTS,
        "the_keyed_session_table_can_be_bounded_and_says_what_the_bound_cost",
    ),
    (
        "wz_dissect_pcap_transfers",
        CAPI_TRANSFER_TESTS,
        "the_transfers_can_be_bounded_and_say_what_the_bound_cost",
    ),
    (
        "wz_dissect_pcap_summary_keyed",
        CAPI,
        "the_keyed_summary_reports_a_bound_that_bit",
    ),
    (
        "--bounded",
        CLI,
        "a_bound_is_never_silent_even_without_the_health_flag",
    ),
];

/// The emitters a bounded door's document is written by: (file, function, what it renders).
pub const EMITTERS: &[(&str, &str, &str)] = &[
    (
        CAPTURE_REPORT,
        "health_json",
        "the summary document's health object",
    ),
    (CAPTURE_CENSUS, "census_document", "the census document"),
    (CAPTURE_FIELDS, "document_selected", "the field document"),
    (
        CAPTURE_SESSIONS,
        "push_table_foot",
        "the session table document",
    ),
    (CAPTURE_TRANSFERS, "push_foot", "the transfers document"),
];

/// `text` without its whole-line `//` comments.
pub fn strip_comments(text: &str) -> String {
    py::splitlines(text)
        .into_iter()
        .filter(|line| !py::lstrip(line).starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n")
}

static EXTERN_C: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#"pub (?:unsafe )?extern "C" fn (wz_[a-z_0-9]+)"#,
        pyre::NONE,
    )
});

/// Every `extern "C"` function in `src`, sliced to the next one, comments removed; a name
/// defined twice keeps its first place and its last body.
pub fn extern_c_bodies(src: &str) -> Vec<(String, String)> {
    let marks: Vec<(usize, &str)> = EXTERN_C
        .finditer(src)
        .iter()
        .map(|m| (m.start(), m.g(1)))
        .collect();
    let end = src.find("\nmod tests {").unwrap_or(src.len());
    let mut bodies: Vec<(String, String)> = Vec::new();
    for (i, (at, name)) in marks.iter().enumerate() {
        let stop = marks.get(i + 1).map_or(end, |next| next.0);
        // A slice whose end is before its start is empty, as Python's is.
        let body = strip_comments(src.get(*at..stop.max(*at)).unwrap_or(""));
        match bodies.iter_mut().find(|(n, _)| n == name) {
            Some(slot) => slot.1 = body,
            None => bodies.push((name.to_string(), body)),
        }
    }
    bodies
}

static NEXT_FN: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\n\s*(?:pub )?(?:async )?fn ", pyre::NONE));

/// One `fn name(` and everything up to the next `fn` at any indent, comments removed.
pub fn fn_body(src: &str, name: &str) -> Option<String> {
    let head = Re::new(
        &format!(r"\bfn {}\s*(?:<[^>{{}}]*>)?\s*\(", pyre::escape(name)),
        pyre::NONE,
    );
    let m = head.search(src)?;
    let rest = &src[m.end()..];
    let body = match NEXT_FN.search(rest) {
        Some(next) => &rest[..next.start()],
        None => rest,
    };
    Some(strip_comments(body))
}

static STR_CONST: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"\bconst\s+([A-Z][A-Z0-9_]*)\s*:\s*&(?:'static\s+)?str\s*=\s*(.*?);",
        pyre::S,
    )
});

/// Every `&str` constant of `src` as `STR_CONST.findall` gives it: (name, text), in order.
fn str_consts(src: &str) -> Vec<(String, String)> {
    STR_CONST
        .finditer(src)
        .iter()
        .map(|m| (m.g(1).to_string(), m.g(2).to_string()))
        .collect()
}

/// `body` with every `&str` constant it names appended as the constant's own text; a constant
/// named only by one appended before it is seen too, as the script's growing text sees it.
pub fn with_constants(src: &str, body: &str) -> String {
    let mut consts: Vec<(String, String)> = Vec::new();
    for (name, text) in str_consts(src) {
        match consts.iter_mut().find(|(n, _)| *n == name) {
            Some(slot) => slot.1 = text,
            None => consts.push((name, text)),
        }
    }
    let mut out = body.to_string();
    for (name, text) in consts {
        let named = Re::new(&format!(r"\b{}\b", pyre::escape(&name)), pyre::NONE);
        if named.is_match(&out) {
            out.push('\n');
            out.push_str(&text);
        }
    }
    out
}

/// The text of `rel`, or the last line of the traceback a missing file ends the script with.
fn source<'c>(corpus: &'c Corpus, root: &std::path::Path, rel: &str) -> Result<&'c str, String> {
    match corpus.text(rel) {
        Ok(Some(text)) => Ok(text),
        _ => {
            let shown = root.join(rel).display().to_string();
            Err(format!(
                "FileNotFoundError: [Errno 2] No such file or directory: {}",
                crate::text::py_str(&shown)
            ))
        }
    }
}

/// The name of a path's last component, as `pathlib.Path.name` gives it.
fn file_name(rel: &str) -> &str {
    rel.rsplit('/').next().unwrap_or(rel)
}

/// The findings of the four checks over a tree, and the bounded readers found; `Err` is what
/// ends the run before any finding.
pub fn findings(corpus: &Corpus, root: &std::path::Path) -> Result<(Vec<String>, usize), String> {
    let capi = source(corpus, root, CAPI)?;
    let cli = source(corpus, root, CLI)?;
    let mut found: BTreeSet<String> = BTreeSet::new();
    for (name, body) in extern_c_bodies(capi) {
        if BOUNDED_CTORS.iter().any(|ctor| body.contains(ctor)) {
            found.insert(name);
        }
    }
    let cli_code = strip_comments(cli);
    if BOUNDED_CTORS.iter().any(|ctor| cli_code.contains(ctor)) {
        found.insert("--bounded".to_string());
    }
    if found.is_empty() {
        return Err(
            "bounded-output-parity: FAIL -- found NO bounded reader in either surface. An empty \
             population is indistinguishable from total compliance, so it cannot pass; the \
             constructor names this gate looks for have probably been renamed."
                .to_string(),
        );
    }
    let doors: BTreeSet<&str> = DOORS.iter().map(|(door, _, _)| *door).collect();
    let mut out = Vec::new();
    for door in found.iter().filter(|d| !doors.contains(d.as_str())) {
        out.push(format!(
            "`{door}` builds a bounded dissection and this table does not name it. Add it with the \
             test that asserts its document carries `{GROUP}` -- a door that can bite and cannot \
             say so is the whole reason this gate exists"
        ));
    }
    for door in doors.iter().filter(|d| !found.contains(**d)) {
        out.push(format!(
            "the table names `{door}` and no bounded reader by that name is left in the source -- \
             the row is stale"
        ));
    }
    let mut rows: Vec<&(&str, &str, &str)> = DOORS.iter().collect();
    rows.sort_by_key(|(door, _, _)| *door);
    for (door, path, test) in rows {
        if !found.contains(*door) {
            continue;
        }
        let src = source(corpus, root, path)?;
        match fn_body(src, test).map(|body| with_constants(src, &body)) {
            None => out.push(format!(
                "`{door}`'s row names test `{test}`, which is not in {} -- a renamed test holds \
                 nothing",
                file_name(path)
            )),
            Some(body) if !body.contains(GROUP_KEY) => out.push(format!(
                "`{door}`'s row names test `{test}` and that test does not assert on the `{GROUP}` \
                 KEY. It may still assert something true; it is not asserting the thing this row \
                 claims"
            )),
            Some(_) => {}
        }
    }
    let mut emitters: Vec<&(&str, &str, &str)> = EMITTERS.iter().collect();
    emitters.sort_by_key(|(path, _, _)| file_name(path));
    for (path, function, what) in emitters {
        let src = source(corpus, root, path)?;
        match fn_body(src, function) {
            None => out.push(format!(
                "`{function}` is not in {}, so {what} has no emitter this gate can read",
                file_name(path)
            )),
            Some(body) if !body.contains(GROUP_KEY) && !GROUP_WRITER_KEY.is_match(&body) => out
                .push(format!(
                    "`{function}` in {} does not render the `{GROUP}` KEY, so {what} cannot say \
                     what a ceiling cost however many doors are pinned",
                    file_name(path)
                )),
            Some(_) => {}
        }
    }
    Ok((out, found.len()))
}

/// The run over a corpus: what it prints and its exit code.
fn run(corpus: &Corpus, root: &std::path::Path) -> Report {
    let (found, count) = match findings(corpus, root) {
        Ok(result) => result,
        Err(message) => return Report::refused(message),
    };
    let mut report = Report::default();
    if !found.is_empty() {
        report.code = 1;
        report.err("bounded-output-parity: FAIL");
        for line in found {
            report.err(format!("  - {line}"));
        }
        report.err(
            "\n  Edit tools/wz-verify/wz-verify/src/gates/bounded_output_parity.rs in the same commit \
             as the change.",
        );
        return report;
    }
    report.out(format!(
        "  bounded-output-parity: {count} bounded reader(s), each pinned to a test that asserts \
         `{GROUP}`; {} emitter(s) render it",
        EMITTERS.len()
    ));
    report
}

/// The gate.
pub struct BoundedOutputParity;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &BoundedOutputParity;

impl Gate for BoundedOutputParity {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify bounded_output_parity")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    /// The script takes no argument.
    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    fn check(&self, cx: &Context) -> Report {
        match cx.corpus() {
            Ok(corpus) => run(corpus, cx.root()),
            Err(e) => Report::refused(format!("bounded-output-parity: FAIL -- {e}")),
        }
    }

    /// The script has no selftest: `--selftest`, like any argv, runs the check.
    fn selftest(&self, cx: &Context) -> Report {
        self.check(cx)
    }

    fn main(&self, cx: &Context, _argv: &[String]) -> Report {
        self.check(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::{extern_c_bodies, fn_body, run, strip_comments, with_constants, CAPI, CLI};
    use std::path::Path;
    use wz_corpus::Corpus;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "bounded_output_parity");
    }

    /// A tree whose every door and emitter holds, one file per source the gate reads.
    fn sound() -> Vec<(String, String)> {
        let door = |name: &str| {
            format!(
                "pub extern \"C\" fn {name}() {{\n    Dissection::from_capture_bounded(x);\n}}\n"
            )
        };
        let test = |name: &str| {
            format!("fn {name}() {{\n    assert!(s.contains(\"\\\"dropped_by_limits\\\"\"));\n}}\n")
        };
        let mut capi = String::new();
        for name in [
            "wz_dissect_pcap_summary_bounded",
            "wz_dissect_pcap_census_bounded",
            "wz_dissect_pcap_census_where_limited",
            "wz_dissect_pcap_fields_limited",
            "wz_dissect_pcap_fields_where_limited",
            "wz_dissect_pcap_session_table_keyed",
            "wz_dissect_pcap_summary_keyed",
            "wz_dissect_pcap_transfers",
        ] {
            capi.push_str(&door(name));
        }
        capi.push_str("\nmod tests {\n");
        for name in [
            "the_bounded_door_reports_a_bound_that_bit",
            "the_census_reports_what_its_caps_cost",
            "a_narrowed_census_can_be_bounded_and_says_what_the_bound_cost",
            "the_field_layer_can_be_bounded_and_says_what_the_bound_cost",
            "a_narrowed_field_document_can_be_bounded_and_says_what_the_bound_cost",
            "the_keyed_summary_reports_a_bound_that_bit",
        ] {
            capi.push_str(&test(name));
        }
        capi.push_str("}\n");
        let cli = format!(
            "fn bounded() {{ Dissection::from_capture_declaring_bounded(x) }}\n{}",
            test("a_bound_is_never_silent_even_without_the_health_flag")
        );
        let emit = |name: &str| {
            format!("fn {name}() {{\n    w.push_str(\"\\\"dropped_by_limits\\\":\");\n}}\n")
        };
        vec![
            (CAPI.to_string(), capi),
            (CLI.to_string(), cli),
            (
                "crates/wz-capi-dissect/src/tests/session_table.rs".to_string(),
                test("the_keyed_session_table_can_be_bounded_and_says_what_the_bound_cost"),
            ),
            ("crates/wz-capture/src/report.rs".to_string(), emit("health_json")),
            ("crates/wz-capture/src/census_json.rs".to_string(), emit("census_document")),
            (
                "crates/wz-capture/src/fields_json.rs".to_string(),
                "fn document_selected<W: DocOut>(out: &mut W) {\n    out.key(\"dropped_by_limits\");\n}\n"
                    .to_string(),
            ),
            (
                "crates/wz-capture/src/session_table_json.rs".to_string(),
                emit("push_table_foot"),
            ),
            (
                "crates/wz-capi-dissect/src/tests/transfers.rs".to_string(),
                test("the_transfers_can_be_bounded_and_say_what_the_bound_cost"),
            ),
            (
                "crates/wz-capture/src/transfers_json.rs".to_string(),
                emit("push_foot"),
            ),
        ]
    }

    fn report_of(files: Vec<(String, String)>) -> super::Report {
        run(&Corpus::in_memory(files), Path::new("/r"))
    }

    #[test]
    fn bounded_output_parity_passes_a_sound_tree() {
        let report = report_of(sound());
        assert_eq!(report.code, 0, "{}", report.stderr);
        assert_eq!(
            report.stdout,
            "  bounded-output-parity: 9 bounded reader(s), each pinned to a test that asserts `dropped_by_limits`; 5 emitter(s) render it\n"
        );
    }

    #[test]
    fn bounded_output_parity_refuses_a_door_no_row_names_and_a_stale_row() {
        let mut files = sound();
        files[0].1 = files[0].1.replace(
            "wz_dissect_pcap_summary_keyed",
            "wz_dissect_pcap_new_bounded",
        );
        let report = report_of(files);
        assert_eq!(report.code, 1);
        assert!(report.stderr.starts_with("bounded-output-parity: FAIL\n"));
        assert!(report
            .stderr
            .contains("  - `wz_dissect_pcap_new_bounded` builds a bounded dissection"));
        assert!(report.stderr.contains(
            "the table names `wz_dissect_pcap_summary_keyed` and no bounded reader by that name"
        ));
        assert!(report.stderr.ends_with(
            "\n\n  Edit tools/wz-verify/wz-verify/src/gates/bounded_output_parity.rs in the same \
                 commit as the change.\n"
        ));
    }

    #[test]
    fn bounded_output_parity_refuses_a_test_that_does_not_assert_the_key() {
        let mut files = sound();
        files[1].1 = files[1]
            .1
            .replace("\\\"dropped_by_limits\\\"", "\\\"dropped\\\"");
        let report = report_of(files);
        assert!(report.stderr.contains(
            "`--bounded`'s row names test `a_bound_is_never_silent_even_without_the_health_flag` and that test does not assert"
        ));
        let mut files = sound();
        files[2].1 = "fn renamed() {}\n".to_string();
        assert!(report_of(files)
            .stderr
            .contains("which is not in session_table.rs -- a renamed test holds nothing"));
    }

    #[test]
    fn bounded_output_parity_refuses_an_emitter_without_the_group() {
        let mut files = sound();
        files[5].1 = files[5].1.replace("dropped_by_limits", "dropped");
        let report = report_of(files);
        assert!(report.stderr.contains(
            "`document_selected` in fields_json.rs does not render the `dropped_by_limits` KEY"
        ));
    }

    #[test]
    fn bounded_output_parity_refuses_an_empty_population_and_a_missing_source() {
        let mut files = sound();
        files[0].1 = String::new();
        files[1].1 = String::new();
        let report = report_of(files);
        assert!(report
            .stderr
            .starts_with("bounded-output-parity: FAIL -- found NO bounded reader"));
        let report = report_of(sound().into_iter().skip(1).collect());
        assert_eq!(
            report.stderr,
            "FileNotFoundError: [Errno 2] No such file or directory: '/r/crates/wz-capi-dissect/src/lib.rs'\n"
        );
    }

    #[test]
    fn bounded_output_parity_reads_code_and_not_prose() {
        let src = "/// calls from_capture_bounded\npub extern \"C\" fn wz_a() {}\n// from_capture_bounded\npub unsafe extern \"C\" fn wz_b() { from_capture_bounded() }\n";
        let bodies = extern_c_bodies(src);
        assert_eq!(bodies.len(), 2);
        assert!(!bodies[0].1.contains("from_capture_bounded"));
        assert!(bodies[1].1.contains("from_capture_bounded()"));
        assert_eq!(strip_comments("a\n  // b\nc\n"), "a\nc");
        let body = fn_body(
            "fn t<A: B>(x) {\n    // \"k\"\n    y\n}\n  pub fn u() {}\n",
            "t",
        )
        .unwrap();
        assert_eq!(body, "x) {\n    y\n}");
        assert!(fn_body("fn tt() {}", "t").is_none());
    }

    #[test]
    fn bounded_output_parity_sees_the_key_through_one_constant() {
        let src = "const EXPECTED: &str = \"{\\\"dropped_by_limits\\\":1}\";\nconst OTHER: &'static str = EXPECTED_TOO;\nfn t() { assert_eq!(s, EXPECTED); }\n";
        let body = fn_body(src, "t").unwrap();
        let seen = with_constants(src, &body);
        assert!(seen.contains(super::GROUP_KEY));
        assert!(!with_constants(src, "nothing named").contains(super::GROUP_KEY));
    }

    /// A megabyte of code before what the gate looks for: more than a search of the whole text on
    /// a backtracking engine can walk.
    fn filler() -> String {
        "    let a = b + 1;\n".repeat(70_000)
    }

    #[test]
    fn bounded_output_parity_finds_a_test_past_a_megabyte_of_source() {
        let src = format!(
            "{}const EXPECTED: &str = \"{{\\\"dropped_by_limits\\\":1}}\";\n{}fn the_test() {{\n    assert_eq!(s, EXPECTED);\n}}\nfn next() {{}}\n",
            filler(),
            filler()
        );
        assert!(src.len() > 2_000_000);
        let body = fn_body(&src, "the_test").expect("the test is found");
        assert_eq!(body, ") {\n    assert_eq!(s, EXPECTED);\n}");
        assert!(with_constants(&src, &body).contains(super::GROUP_KEY));
        let mut files = sound();
        files[0].1 = format!("{}{}", filler(), files[0].1);
        let report = report_of(files);
        assert_eq!(report.code, 0, "{}", report.stderr);
    }

    #[test]
    fn bounded_output_parity_needs_a_word_boundary_before_fn_and_const() {
        let src = "xfn t() { a }\nfn t() { b }\n";
        assert_eq!(fn_body(src, "t").unwrap(), ") { b }");
        assert!(fn_body("_fn t() {}", "t").is_none());
        let src = "notconst A: &str = \"x\";\nconst B: &str = \"y\"; const C: &'static str = \"z\";\nfn t() { A; B; C }\n";
        let body = fn_body(src, "t").unwrap();
        assert_eq!(with_constants(src, &body), ") { A; B; C }\n\"y\"\n\"z\"");
    }
}
