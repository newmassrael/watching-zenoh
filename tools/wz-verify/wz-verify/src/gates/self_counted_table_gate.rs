// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `self-counted-table`: a list written in the source must not be checked against its own
//! length.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! self_counted_table_gate`. It is the port of the script of the same name, whose output it gave
//! byte for byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! A list written in the source is not checked against its own length. The population is every
//! binding in tracked Rust whose initialiser opens a collection literal (`vec![...]`, `[...]`,
//! `&[...]`), `let`, `const` or `static`; a finding is one of them asserted equal to an integer
//! literal by `assert_eq!(x.len(), N)` or `assert!(x.len() == N)`, with one alias hop followed, and
//! a `let mut` grown before the assertion is read as a product rather than a table.
//!
//! # Differences from the script
//! 1. The sources are the corpus's `.rs` files under `crates/`, where the script globs the disk
//!    (`rglob`), so an untracked or ignored file there is read by the script only. A path part
//!    named `target` or `vendor` is skipped by both; the script also skips one in the absolute
//!    path above the tree.
//! 2. Offsets are bytes where the script's are characters; every offset is only compared with
//!    another or counted in newlines, so no finding moves.
//! 3. The selftest's fixture is scanned as `src/fixture.rs` of an in-memory tree, where the
//!    script writes it to a temporary directory; a failing selftest prints that path.

use std::sync::LazyLock;

use wz_corpus::py::{is_space, universal_newlines};
use wz_corpus::pyre::{self, Re};
use wz_corpus::Corpus;

use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::text::py_str_list;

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

static BINDING: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        concat!(
            r"^[ \t]*(?:pub(?:\([^)]*\))?\s+)?",
            r"let(\s+mut)?\s+([A-Za-z_][A-Za-z0-9_]*)\s*(?::[^=\n]*)?=\s*([^\n]*)$",
            r"|^[ \t]*(?:pub(?:\([^)]*\))?\s+)?",
            r"(const|static)\s+(?:mut\s+)?([A-Za-z_][A-Za-z0-9_]*)\s*:[^=\n]*=\s*([^\n]*)$",
        ),
        pyre::M,
    )
});
/// The methods that change a collection's length.
const GROWS: &str = concat!(
    r"\.\s*(?:push|push_str|extend|extend_from_slice|insert|append|clear",
    r"|truncate|remove|retain|pop|drain|resize|dedup|split_off)\s*\("
);
/// A function opening, read at a line start: the script's `FN_OPENS` without its `^`, matched
/// at each line start in turn so that a search from an offset sees only real line starts.
static FN_OPENS_AT: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        concat!(
            r"[ \t]*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?(?:unsafe\s+)?",
            r#"(?:extern\s+"[^"]*"\s+)?fn\s+[A-Za-z_]"#,
        ),
        pyre::NONE,
    )
});
/// Written before a name, a character that makes it a field or part of a longer identifier: a
/// local measured from a field of the same name is the mistake the class exists to prevent.
const NOT_A_FIELD: &str = r"(?<![A-Za-z0-9_.])";
static LITERAL: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^&?\s*(?:alloc::)?(?:vec!\[|\[)", pyre::NONE));
static ALIAS: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^([A-Za-z_][A-Za-z0-9_:]*)\s*;?$", pyre::NONE));
static COUNTED: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        concat!(
            r"assert_eq!\(\s*([A-Za-z_][A-Za-z0-9_]*)\s*\.len\(\)\s*,\s*(\d+)",
            r"|assert!\(\s*([A-Za-z_][A-Za-z0-9_]*)\s*\.len\(\)\s*==\s*(\d+)",
        ),
        pyre::NONE,
    )
});

/// `text` with whole-line `//` comments blanked, line numbering preserved.
fn without_line_comments(text: &str) -> String {
    text.split('\n')
        .map(|line| {
            if line.trim_start_matches(is_space).starts_with("//") {
                ""
            } else {
                line
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// One binding: its offset, kind (`let`, `let mut`, `const`, `static`), name and initialiser.
#[derive(Clone, Debug)]
struct Binding {
    pos: usize,
    kind: String,
    name: String,
    init: String,
}

impl Binding {
    fn is_let(&self) -> bool {
        self.kind.starts_with("let")
    }
}

/// Every binding, in file order.
fn bindings_of(text: &str) -> Vec<Binding> {
    BINDING
        .finditer(text)
        .into_iter()
        .map(|m| match m.get(2).filter(|name| !name.is_empty()) {
            Some(name) => Binding {
                pos: m.start(),
                kind: if m.get(1).is_some_and(|g| !g.is_empty()) {
                    "let mut"
                } else {
                    "let"
                }
                .to_string(),
                name: name.to_string(),
                init: wz_corpus::py::strip(m.g(3)).to_string(),
            },
            None => Binding {
                pos: m.start(),
                kind: m.g(4).to_string(),
                name: m.g(5).to_string(),
                init: wz_corpus::py::strip(m.g(6)).to_string(),
            },
        })
        .collect()
}

/// `FN_OPENS.search(text, from, end)`: the offset of the first function opening that starts at
/// a line start in `[from, end)`.
fn fn_opens(text: &str, from: usize, end: usize) -> Option<usize> {
    let end = end.min(text.len());
    let bytes = text.as_bytes();
    (from..end)
        .filter(|&s| s == 0 || bytes[s - 1] == b'\n')
        .find(|&s| FN_OPENS_AT.match_(&text[s..end]).is_some())
}

/// The binding in force for `name` at `at`: the nearest preceding `let` in the same function,
/// else a `const` or `static` of the file.
fn in_force<'b>(name: &str, at: usize, bindings: &'b [Binding], text: &str) -> Option<&'b Binding> {
    let mut best: Option<&Binding> = None;
    for row in bindings {
        if row.name != name {
            continue;
        }
        if row.is_let() {
            if row.pos < at
                && fn_opens(text, row.pos + 1, at).is_none()
                && best.is_none_or(|best| row.pos > best.pos)
            {
                best = Some(row);
            }
        } else if best.is_none_or(|best| !best.is_let()) {
            best = Some(row);
        }
    }
    best
}

/// Where `name`'s binding at `pos` stops being the one in force: the next `let` of that name or
/// the next function opening; none for neither.
fn shadow(name: &str, pos: usize, bindings: &[Binding], text: &str) -> Option<usize> {
    let mut ends: Vec<usize> = bindings
        .iter()
        .filter(|b| b.name == name && b.is_let() && b.pos > pos)
        .map(|b| b.pos)
        .collect();
    if !text.is_empty() {
        if let Some(next) = fn_opens(text, pos + 1, text.len()) {
            ends.push(next);
        }
    }
    ends.into_iter().min()
}

/// Whether `name` is lengthened between `pos` and `end` (none = the end of the text), or given another value there,
/// which is no literal a reader can count.
fn grown_before(name: &str, pos: usize, end: Option<usize>, text: &str) -> bool {
    let grown = Re::new(
        &format!(
            r"{NOT_A_FIELD}{name}\s*{GROWS}|^[ \t]*{name}\s*=(?![=>])",
            name = pyre::escape(name)
        ),
        pyre::M,
    );
    grown
        .search_in(text, pos, end.unwrap_or(text.len()))
        .is_some()
}

fn is_source_literal(name: &str, at: usize, bindings: &[Binding], text: &str, depth: u8) -> bool {
    let Some(row) = in_force(name, at, bindings, text) else {
        return false;
    };
    if row.kind == "let mut" {
        let end = shadow(name, row.pos, bindings, text).map_or(at, |end| end.min(at));
        if grown_before(name, row.pos, Some(end), text) {
            return false;
        }
    }
    if LITERAL.match_(&row.init).is_some() {
        return true;
    }
    if depth == 0 {
        if let Some(alias) = ALIAS.match_(&row.init) {
            let target = alias.g(1);
            let target = target.rsplit("::").next().unwrap_or(target);
            return is_source_literal(target, at, bindings, text, 1);
        }
    }
    false
}

/// `(bindings examined, findings)` over `(path, text)` sources.
fn scan<'s>(sources: impl IntoIterator<Item = (&'s str, &'s str)>) -> (usize, Vec<String>) {
    let mut examined = 0;
    let mut findings = Vec::new();
    for (path, raw) in sources {
        let text = without_line_comments(&universal_newlines(raw));
        let bindings = bindings_of(&text);
        for binding in &bindings {
            if LITERAL.match_(&binding.init).is_none() {
                continue;
            }
            if binding.kind == "let mut"
                && grown_before(
                    &binding.name,
                    binding.pos,
                    shadow(&binding.name, binding.pos, &bindings, &text),
                    &text,
                )
            {
                continue;
            }
            examined += 1;
        }
        for m in COUNTED.finditer(&text) {
            let name = m.get(1).unwrap_or_else(|| m.g(3));
            let count = m.get(2).unwrap_or_else(|| m.g(4));
            if !is_source_literal(name, m.start(), &bindings, &text, 0) {
                continue;
            }
            let line = text[..m.start()].matches('\n').count() + 1;
            findings.push(format!(
                "{path}:{line}: `{name}` is a list written in this source and it is checked \
                 against the literal {count}. That compares the list to its own length: the only \
                 edit that moves the count is the edit that moves the list, so what the \
                 assertion was written to catch cannot reach it. Derive the number, or compare \
                 against the set."
            ));
        }
    }
    (examined, findings)
}

/// The `.rs` files under `crates/` the scan reads, vendored and built trees aside.
fn crate_sources(corpus: &Corpus) -> Result<Vec<(&str, &str)>, String> {
    let mut out = Vec::new();
    for file in corpus.files_in(&["crates/**/*.rs"]) {
        let path = file.path();
        if !path.starts_with("crates/") || !path.ends_with(".rs") {
            continue;
        }
        if path
            .split('/')
            .any(|part| part == "target" || part == "vendor")
        {
            continue;
        }
        out.push((path, file.text().map_err(|e| e.to_string())?));
    }
    Ok(out)
}

fn check(corpus: &Corpus) -> Report {
    let mut report = Report::default();
    if !corpus.holds_under("crates") {
        let root = corpus
            .root()
            .map_or_else(|| ".".to_string(), |r| r.display().to_string());
        report.out(format!(
            "self-counted-table: UNREADABLE -- {root}/crates is absent"
        ));
        report.code = 2;
        return report;
    }
    let sources = match crate_sources(corpus) {
        Ok(sources) => sources,
        Err(e) => {
            report.out(format!("self-counted-table: UNREADABLE -- {e}"));
            report.code = 2;
            return report;
        }
    };
    let (examined, findings) = scan(sources);
    if examined == 0 {
        report.out(
            "self-counted-table: FAIL -- no source-written list was found at all, so this scan \
             would report clean over an empty population",
        );
        report.code = 1;
        return report;
    }
    if !findings.is_empty() {
        report.out(format!(
            "self-counted-table: FAIL -- {} of {examined} source list(s)",
            findings.len()
        ));
        for finding in &findings {
            report.out(format!("  {finding}"));
        }
        report.code = 1;
        return report;
    }
    report.out(format!(
        "self-counted-table: {examined} source-written list(s), none checked against a literal \
         count"
    ));
    report
}

const FINDING_MARK: &str = "EXPECT-FINDING";
const SELFTEST_FIXTURE: &str = r#"
fn a_products_count_is_not_this_gates_business() {
    let rows = build_rows();
    assert_eq!(rows.len(), 3, "what the code DID is an ordinary pin");
}
fn a_table_checked_against_its_own_length() {
    let documents = vec![("a", 1), ("b", 2)];
    assert_eq!(documents.len(), 2, "the defect");           // EXPECT-FINDING
}
const ALIASED: &[u8] = SOURCE;
const SOURCE: &[u8] = &[1, 2, 3];
fn through_one_alias_hop() {
    assert!(ALIASED.len() == 3);                            // EXPECT-FINDING
}
fn compared_against_another_derivation_is_the_repair() {
    let expected = vec!["a", "b"];
    assert_eq!(expected.len(), derived().len(), "not a literal, not a finding");
}
fn a_name_reused_later_in_the_file_answers_for_itself() {
    // THE CASE THE FIRST IMPLEMENTATION GOT WRONG, and it got it wrong on
    // seven real sites: a file-wide dictionary let the literal below answer
    // for this product. The binding in force here is the one above the
    // assertion, not the last one of that name in the file.
    let bytes = req.encode_to_vec();
    assert_eq!(bytes.len(), 4, "a product, whatever a later `bytes` holds");
}
fn the_later_binding_of_that_name() {
    let bytes = [0x00, 0xAB, 0xCD, 0xEF];
    assert_eq!(bytes.len(), 4, "and THIS one is the defect");  // EXPECT-FINDING
}
fn a_literal_that_is_then_grown_is_a_product() {
    // THE CASE THE SECOND IMPLEMENTATION GOT WRONG. 400 of this tree's 584
    // `let mut` literal bindings are lengthened after they are written, and
    // the count asserted of them is the loop's, not the literal's.
    let mut wire = vec![0x0A];
    for _ in 0..10 {
        wire.extend_from_slice(&[0x00]);
    }
    assert_eq!(wire.len(), 11, "the loop's count, not the literal's");
}
fn a_literal_that_is_given_another_value_is_a_product() {
    let mut orders = vec![Vec::new()];
    for entry in entries {
        orders = orders.into_iter().flat_map(every_place_of(entry)).collect();
    }
    assert_eq!(orders.len(), 120, "the last value's count, not the literal's");
}
fn a_let_mut_compared_is_still_a_list() {
    let mut pair = vec!["a", "b"];
    let same =
        pair == other;
    assert_eq!(pair.len(), 2, "a comparison gives it no value");  // EXPECT-FINDING
}
fn a_let_mut_that_is_never_grown_is_still_a_list() {
    let mut table = vec!["a", "b"];
    assert_eq!(table.len(), 2, "mut and untouched is still written down");  // EXPECT-FINDING
}
fn a_field_of_that_name_is_not_this_binding() {
    // THE CASE THE THIRD IMPLEMENTATION GOT WRONG. `push_zint`'s
    // `let mut buf = [0u8; VLE_LEN]` -- a fixed array, ungrowable -- was read
    // as grown by a `state.buf.extend_from_slice`.
    //
    // ⚠ THE FIELD IS IN THIS FUNCTION ON PURPOSE. Written one function down
    // it is masked by the fn bound, and the arm passes whether or not the
    // field fix is in place -- born green, which is this workspace's most
    // expensive fixture defect and was made once more right here.
    let mut buf = [0u8, 0u8];
    state.buf.extend_from_slice(&[1]);
    assert_eq!(buf.len(), 2, "a field namesake is not this local");  // EXPECT-FINDING
}
fn a_binding_does_not_reach_past_its_function() {
    let table = vec!["a", "b", "c"];
    drop(table);
}
fn the_next_function_sees_a_parameter_of_that_name(table: &[u8]) {
    assert_eq!(table.len(), 3, "a parameter, not the list one function up");
}
/// A DOC COMMENT THAT QUOTES THE DEFECT IS NOT THE DEFECT. The round that
/// repaired the first real finding explained itself by writing
/// `assert_eq!(quoted.len(), 22)` in prose, and the scan reported the
/// explanation. Prose is not code.
const quoted: &[u8] = &[1];
fn prose_is_not_code() {}
"#;

fn selftest() -> Report {
    let mut report = Report::default();
    let mut want: Vec<String> = wz_corpus::py::splitlines(SELFTEST_FIXTURE)
        .iter()
        .enumerate()
        .filter(|(_, line)| line.contains(FINDING_MARK))
        .map(|(i, _)| (i + 1).to_string())
        .collect();
    want.sort();
    let (examined, findings) = scan([("src/fixture.rs", SELFTEST_FIXTURE)]);
    if want.len() < 2 || examined < want.len() {
        report.out(format!(
            "self-counted-table: SELFTEST FAIL -- the fixture marks {} finding(s) and the scan \
             examined {examined} source list(s); a population it cannot see would make the arm \
             below pass by having nothing to look at",
            want.len()
        ));
        report.code = 1;
        return report;
    }
    let mut got: Vec<String> = findings
        .iter()
        .map(|f| f.split(':').nth(1).unwrap_or_default().to_string())
        .collect();
    got.sort();
    if got != want {
        report.out(format!(
            "self-counted-table: SELFTEST FAIL -- the fixture marks lines {} and the scan \
             reported {}. A product's count must not be reported, a source list must not be \
             missed, and a comparison against another derivation is the repair rather than the \
             defect",
            py_str_list(&want),
            py_str_list(&got)
        ));
        for finding in &findings {
            report.out(format!("  {finding}"));
        }
        report.code = 1;
        return report;
    }
    report.out("self-counted-table: selftest OK -- finds both shapes, spares the product");
    report
}

/// The gate.
pub struct SelfCountedTableGate;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &SelfCountedTableGate;

impl Gate for SelfCountedTableGate {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify self_counted_table_gate")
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
            Ok(corpus) => check(corpus),
            Err(e) => {
                let mut report = Report::default();
                report.out(format!("self-counted-table: UNREADABLE -- {e}"));
                report.code = 2;
                report
            }
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    /// The script's argv: exactly one of `--check` and `--selftest`.
    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match argv {
            [mode] if mode == "--selftest" => self.selftest(cx),
            [mode] if mode == "--check" => self.check(cx),
            _ => {
                let mut report = Report::default();
                report.out("usage: wz-verify self_counted_table_gate --check | --selftest");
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
        assert_eq!(super::GATE.name(), "self_counted_table_gate");
    }

    #[test]
    fn self_counted_table_gate_selftest_finds_both_shapes() {
        let report = selftest();
        assert_eq!(
            (report.code, report.stdout.as_str()),
            (
                0,
                "self-counted-table: selftest OK -- finds both shapes, spares the product\n"
            )
        );
    }

    #[test]
    fn self_counted_table_gate_reports_the_fixture_lines_it_marks() {
        let (examined, findings) = scan([("src/fixture.rs", SELFTEST_FIXTURE)]);
        let lines: Vec<&str> = findings
            .iter()
            .map(|f| f.split(':').nth(1).unwrap_or_default())
            .collect();
        assert_eq!(lines, ["8", "13", "29", "52", "56", "69"]);
        assert!(examined >= 5, "{examined}");
    }

    #[test]
    fn self_counted_table_gate_reads_a_function_opening_only_at_a_line_start() {
        let text = "let a = 1; fn x() {}\n  pub fn y() {}\n";
        assert_eq!(fn_opens(text, 1, text.len()), Some(21));
        assert_eq!(fn_opens("fn a() {}\n", 0, 10), Some(0));
        assert_eq!(fn_opens(text, 22, text.len()), None);
    }

    #[test]
    fn self_counted_table_gate_does_not_read_a_field_as_the_local() {
        let text = "let mut buf = [0u8];\nstate.buf.push(1);\nbuf.push(2);\n";
        assert!(!grown_before("buf", 0, Some(40), text));
        assert!(grown_before("buf", 0, None, text));
    }

    #[test]
    fn self_counted_table_gate_reads_only_crates_outside_target_and_vendor() {
        let corpus = Corpus::in_memory([
            ("crates/a/src/lib.rs", "fn f() {}\n"),
            ("crates/a/vendor/x.rs", "fn f() {}\n"),
            ("target/y.rs", "fn f() {}\n"),
            ("tools/z.rs", "fn f() {}\n"),
        ]);
        let paths: Vec<&str> = crate_sources(&corpus)
            .unwrap()
            .into_iter()
            .map(|(p, _)| p)
            .collect();
        assert_eq!(paths, ["crates/a/src/lib.rs"]);
    }

    #[test]
    fn self_counted_table_gate_refuses_an_empty_population() {
        let corpus = Corpus::in_memory([("crates/a/src/lib.rs", "fn f() {}\n")]);
        let report = check(&corpus);
        assert_eq!(report.code, 1);
        assert!(report.stdout.contains("no source-written list"));
    }

    #[test]
    fn self_counted_table_gate_sees_growth_after_a_long_prefix() {
        // A literal that is grown, far into a large file: the search for the growth must not
        // depend on how much text precedes the binding.
        let filler = "x\n".repeat(1_500_000);
        let tail = "fn f() {\n    let mut sent = vec![1];\n    sent.push(2);\n}\n";
        let text = format!("{filler}{tail}");
        let pos = filler.len() + "fn f() {\n".len();
        assert!(grown_before("sent", pos, None, &text));
        let (examined, _) = scan([("src/big.rs", text.as_str())]);
        assert_eq!(examined, 0);
        assert!(!grown_before("sent", pos, Some(pos + 30), &text));
        assert!(!grown_before("ent", pos, None, &text));
    }
}
