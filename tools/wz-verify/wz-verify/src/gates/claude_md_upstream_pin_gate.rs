// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `claude-md-upstream-pin`: `CLAUDE.md` and the Rust constants that hand the pin out state the
//! upstream version `UPSTREAM_VERSION` holds.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! claude_md_upstream_pin_gate`. It is the port of the script of the same name, whose output it
//! gave byte for byte; that script is deleted, and the rule is this file's. The constant is read
//! from the census module's Python syntax (`wz_corpus::pyparse`), never by a pattern over its text.
//!
//! # The rule
//!
//! The upstream version `CLAUDE.md` states is the pin the tree enforces. The `## External
//! references` section must hold at least one bullet that names `UPSTREAM_VERSION`; every such
//! bullet states at least one version-shaped token, and every such token equals the constant in
//! `upstream_feature_census.py`. A section or a bullet that is missing, or a bullet that names the
//! constant and states no number, is a finding: a population of zero is a measurement that did not
//! happen.
//!
//! # Differences from the script
//!
//! 1. A census module that does not parse is refused with the parser's reason in the
//!    parentheses, not CPython's `SyntaxError` text.
//! 2. A file that cannot be read is refused naming the corpus's reason, except a missing file,
//!    which is named as Python's `FileNotFoundError` names it.

use std::path::Path;
use std::sync::LazyLock;

use wz_corpus::ast::{C, K};
use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, pyparse, Corpus};

use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::text::py_str;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[
        "CLAUDE.md",
        "crates/wz-open-plan/src/zenoh_config.rs",
        "scripts/lib/upstream_feature_census.py",
    ],
    env: &[],
    outside: &["the location of the tree"],
};

const CLAUDE_MD: &str = "CLAUDE.md";
const CENSUS: &str = "scripts/lib/upstream_feature_census.py";
const CONSTANT: &str = "UPSTREAM_VERSION";
const SECTION_HEADING: &str = "## External references";

/// The Rust constants that state the pin as data a door hands out: (file, name).
const RUST_PINS: &[(&str, &str)] = &[(
    crate::pylib::config_reader_source::ZENOH_CONFIG_RS,
    "ZENOH_LAYOUT_VERSION",
)];

/// A Rust string constant's declaration, anchored to a whole line.
static RUST_CONST: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#"^\s*pub const (\w+): &(?:'static )?str = "([^"]*)";\s*$"#,
        pyre::M,
    )
});

/// A version-shaped token.
static VERSION: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"(?<![\w.])\d+\.\d+\.\d+(?:[-+][0-9A-Za-z.]+)?(?![\w])",
        pyre::NONE,
    )
});

/// The gate.
pub struct ClaudeMdUpstreamPin;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &ClaudeMdUpstreamPin;

/// The constant's value, from the module's own syntax.
fn read_pin(census_source: &str) -> Result<String, String> {
    let tree = pyparse::parse(census_source)
        .map_err(|e| format!("{CONSTANT} module does not parse ({e})"))?;
    let mut values: Vec<String> = Vec::new();
    for &node in tree.body() {
        let (targets, value) = match tree.kind(node) {
            K::Assign { targets, value } => (
                targets
                    .iter()
                    .filter_map(|&t| tree.name_id(t))
                    .collect::<Vec<_>>(),
                Some(*value),
            ),
            K::AnnAssign { target, value, .. } => match tree.name_id(*target) {
                Some(name) => (vec![name], *value),
                None => continue,
            },
            _ => continue,
        };
        if targets.contains(&CONSTANT) {
            match value.map(|v| tree.kind(v)) {
                Some(K::Constant(C::Str(s))) => values.push(s.clone()),
                _ => return Err(format!("{CONSTANT} is not assigned a string literal")),
            }
        }
    }
    if values.len() != 1 {
        return Err(format!(
            "{CONSTANT} must be assigned exactly once at module level, found {} assignment(s)",
            values.len()
        ));
    }
    if VERSION.fullmatch(&values[0]).is_none() {
        return Err(format!(
            "{CONSTANT} = {} is not a version-shaped string",
            py_str(&values[0])
        ));
    }
    Ok(values.remove(0))
}

/// The lines of the External references section, heading excluded.
fn section_lines(text: &str) -> Result<Vec<&str>, String> {
    let lines = py::splitlines(text);
    let Some(start) = lines.iter().position(|ln| py::strip(ln) == SECTION_HEADING) else {
        return Err(format!("no `{SECTION_HEADING}` section in CLAUDE.md"));
    };
    let end = (start + 1..lines.len())
        .find(|&i| lines[i].starts_with("## "))
        .unwrap_or(lines.len());
    Ok(lines[start + 1..end].to_vec())
}

/// Each top-level bullet with its indented continuation lines.
fn bullets(lines: &[&str]) -> Vec<String> {
    let mut out: Vec<Vec<&str>> = Vec::new();
    let mut open = false;
    for ln in lines {
        if ln.starts_with("- ") {
            out.push(vec![ln]);
            open = true;
        } else if open && (ln.starts_with(' ') || ln.starts_with('\t')) && !py::strip(ln).is_empty()
        {
            if let Some(current) = out.last_mut() {
                current.push(ln);
            }
        } else {
            open = false;
        }
    }
    out.into_iter().map(|b| b.join("\n")).collect()
}

/// Findings; empty means the statement of record agrees with the pin.
fn grade(claude_text: &str, pin: &str) -> Vec<String> {
    let section = match section_lines(claude_text) {
        Ok(section) => section,
        Err(e) => return vec![e],
    };
    let holders: Vec<String> = bullets(&section)
        .into_iter()
        .filter(|b| b.contains(CONSTANT))
        .collect();
    if holders.is_empty() {
        return vec![format!(
            "no bullet in `{SECTION_HEADING}` names `{CONSTANT}`: nothing states which upstream \
             version this tree compares against and where that is read from, and a population of \
             zero is not a pass"
        )];
    }
    let mut findings = Vec::new();
    for b in &holders {
        let first = py::splitlines(b).first().copied().unwrap_or("");
        let label: String = first.chars().take(60).collect();
        let mut tokens = VERSION.findall(b);
        if tokens.is_empty() {
            findings.push(format!(
                "the bullet `{label}...` names `{CONSTANT}` and states no version: there is \
                 nothing for the reader to rely on or for this gate to check"
            ));
            continue;
        }
        tokens.sort();
        tokens.dedup();
        for t in tokens {
            if t != pin {
                findings.push(format!(
                    "the bullet `{label}...` states version {t} but the tree enforces {pin} \
                     (`{CONSTANT}`)"
                ));
            }
        }
    }
    findings
}

/// Findings for the Rust constants `pins` names, read from `sources` (a file's text, or none
/// for a file that could not be read); empty means every one states the pin.
fn grade_rust(sources: &[(&str, Option<String>)], pins: &[(&str, &str)], pin: &str) -> Vec<String> {
    if pins.is_empty() {
        return vec![
            "no Rust constant is named in RUST_PINS, and a population of zero is not a pass"
                .to_string(),
        ];
    }
    let mut findings = Vec::new();
    for (rel, name) in pins {
        let text = sources
            .iter()
            .find(|(path, _)| path == rel)
            .and_then(|(_, text)| text.as_deref());
        let Some(text) = text else {
            findings.push(format!(
                "{rel} cannot be read, and it is where `{name}` is declared"
            ));
            continue;
        };
        let values: Vec<&str> = RUST_CONST
            .finditer(text)
            .iter()
            .filter(|m| m.g(1) == *name)
            .map(|m| m.g(2))
            .collect();
        if values.len() != 1 {
            findings.push(format!(
                "{rel} declares `pub const {name}: &str` {} time(s); it must be exactly once, or \
                 this gate checks nothing",
                values.len()
            ));
            continue;
        }
        if values[0] != pin {
            findings.push(format!(
                "{rel}: `{name}` states {} but the tree enforces {pin} (`{CONSTANT}`); read again \
                 what it describes against {pin}, then move it",
                values[0]
            ));
        }
    }
    findings
}

/// A file of the tree as `read_text(encoding="utf-8")` reads it, or the reason it cannot.
fn read_text(corpus: &Corpus, root: &Path, rel: &str) -> Result<String, String> {
    match corpus.read(rel) {
        Ok(Some(bytes)) => std::str::from_utf8(bytes)
            .map(py::universal_newlines)
            .map_err(|e| format!("'utf-8' codec can't decode the file: {e}")),
        Ok(None) => Err(format!(
            "[Errno 2] No such file or directory: {}",
            py_str(&root.join(rel).display().to_string())
        )),
        Err(e) => Err(e.to_string()),
    }
}

fn check(corpus: &Corpus, root: &Path) -> Report {
    let fail =
        |message: String| Report::refused(format!("  claude-md-upstream-pin FAIL: {message}"));
    let census = match read_text(corpus, root, CENSUS) {
        Ok(text) => text,
        Err(e) => return fail(format!("cannot read an input ({e})")),
    };
    let pin = match read_pin(&census) {
        Ok(pin) => pin,
        Err(e) => return fail(e),
    };
    let text = match read_text(corpus, root, CLAUDE_MD) {
        Ok(text) => text,
        Err(e) => return fail(format!("cannot read an input ({e})")),
    };
    let mut report = Report::default();
    let findings = grade(&text, &pin);
    if !findings.is_empty() {
        report.err("  claude-md-upstream-pin FAIL:");
        for f in findings {
            report.err(format!("    {f}"));
        }
        report.err(
            "    Fix CLAUDE.md to state the enforced pin; the constant is the SSOT and is not \
             changed to match prose.",
        );
        report.code = 1;
        return report;
    }
    let sources: Vec<(&str, Option<String>)> = RUST_PINS
        .iter()
        .map(|(rel, _)| (*rel, read_text(corpus, root, rel).ok()))
        .collect();
    let rust = grade_rust(&sources, RUST_PINS, &pin);
    if !rust.is_empty() {
        report.err("  claude-md-upstream-pin FAIL:");
        for f in rust {
            report.err(format!("    {f}"));
        }
        report.err(
            "    A Rust constant that hands the pin to a consumer moves with the pin, after what \
             it states has been checked against the new release.",
        );
        report.code = 1;
        return report;
    }
    report.out(format!(
        "  claude-md-upstream-pin: CLAUDE.md and {} Rust constant(s) state {pin}, the enforced pin",
        RUST_PINS.len()
    ));
    report
}

const FIXTURE_HEAD: &str = "# Guide\n\n## License\n\nAGPL-3.0-or-later, see 1.5.0 of nothing.\n\n";

fn doc(bullet: &str, other_section_prose: &str) -> String {
    format!(
        "{FIXTURE_HEAD}{SECTION_HEADING}\n\n- **SCE** - the codegen engine; pinned.\n{bullet}- \
         **zenoh-pico** - vendored, version 0.0.0 unrelated.\n\n## Response style\n\n\
         {other_section_prose}"
    )
}

const GOOD_BULLET: &str = "- **Zenoh (Rust), at the PINNED version** - read `UPSTREAM_VERSION`\n  \
                           (1.10.1; held by this gate).\n";

/// The document rows: name, document, whether it must be refused, and what a finding carries.
fn doc_rows() -> Vec<(&'static str, String, bool, &'static str)> {
    vec![
        ("agrees", doc(GOOD_BULLET, ""), false, ""),
        (
            "drifted token",
            doc(&GOOD_BULLET.replace("1.10.1;", "1.5.0;"), ""),
            true,
            "states version 1.5.0",
        ),
        (
            "one stale token among correct ones",
            doc(&GOOD_BULLET.replace("held by", "was 1.10.0, held by"), ""),
            true,
            "states version 1.10.0",
        ),
        (
            "missing token",
            doc(
                "- **Zenoh (Rust), at the PINNED version** - read `UPSTREAM_VERSION`.\n",
                "",
            ),
            true,
            "states no version",
        ),
        (
            "token only in prose outside the bullet",
            doc(
                "- **Zenoh (Rust)** - read `UPSTREAM_VERSION`.\n",
                "The pin is 1.10.1, written here instead.\n",
            ),
            true,
            "states no version",
        ),
        (
            "bullet no longer names the constant",
            doc(
                "- **Zenoh (Rust)** - version 1.10.1, no constant named.\n",
                "",
            ),
            true,
            "names `UPSTREAM_VERSION`",
        ),
        (
            "no bullet at all (population zero)",
            doc("", ""),
            true,
            "names `UPSTREAM_VERSION`",
        ),
        (
            "section missing",
            "# Guide\n\n- **Zenoh** `UPSTREAM_VERSION` 1.10.1\n".to_string(),
            true,
            "External references",
        ),
        (
            "continuation line carries the stale token",
            doc(
                "- **Zenoh (Rust)** - read `UPSTREAM_VERSION`; compared at 1.10.1,\n  and in \
                 older notes 1.5.0.\n",
                "",
            ),
            true,
            "states version 1.5.0",
        ),
    ]
}

/// The constant reader's rows: source, the value it must read, or the refusal it must give.
const PIN_ROWS: &[(&str, Option<&str>, Option<&str>)] = &[
    ("UPSTREAM_VERSION = \"1.10.1\"\n", Some("1.10.1"), None),
    ("X = 1\n", None, Some("found 0")),
    (
        "UPSTREAM_VERSION = \"1.10.1\"\nUPSTREAM_VERSION = \"1.5.0\"\n",
        None,
        Some("found 2"),
    ),
    ("UPSTREAM_VERSION = f()\n", None, Some("string literal")),
    (
        "UPSTREAM_VERSION = \"latest\"\n",
        None,
        Some("version-shaped"),
    ),
    ("UPSTREAM_VERSION = (\n", None, Some("does not parse")),
];

type RustRow = (
    &'static str,
    Vec<(&'static str, Option<String>)>,
    &'static [(&'static str, &'static str)],
    Option<&'static str>,
);

fn rust_rows() -> Vec<RustRow> {
    const ONE: &[(&str, &str)] = &[("a.rs", "LAYOUT")];
    let src = |s: &str| vec![("a.rs", Some(s.to_string()))];
    vec![
        (
            "states the pin",
            src("pub const LAYOUT: &str = \"1.10.1\";\n"),
            ONE,
            None,
        ),
        (
            "states another version",
            src("pub const LAYOUT: &str = \"1.5.0\";\n"),
            ONE,
            Some("states 1.5.0"),
        ),
        (
            "declared nowhere",
            src("pub const OTHER: &str = \"1.10.1\";\n"),
            ONE,
            Some("0 time(s)"),
        ),
        (
            "declared twice",
            src("pub const LAYOUT: &str = \"1.10.1\";\npub const LAYOUT: &str = \"1.10.1\";\n"),
            ONE,
            Some("2 time(s)"),
        ),
        (
            "file unreadable",
            vec![("a.rs", None)],
            ONE,
            Some("cannot be read"),
        ),
        (
            "no constant named (population zero)",
            vec![],
            &[],
            Some("population of zero"),
        ),
        (
            "a comment that spells it is not a declaration",
            src("// pub const LAYOUT: &str = \"1.10.1\";\n"),
            ONE,
            Some("0 time(s)"),
        ),
    ]
}

fn mark(ok: bool) -> &'static str {
    if ok {
        "ok  "
    } else {
        "BAD "
    }
}

/// The selftest over its fixtures and the tracked constant's text (or why it cannot be read).
fn selftest_over(census: Result<String, String>) -> Report {
    let pin = "1.10.1";
    let mut report = Report::default();
    let mut bad = 0;
    for (name, document, should_fail, needle) in doc_rows() {
        let findings = grade(&document, pin);
        let failed = !findings.is_empty();
        let ok =
            failed == should_fail && (!should_fail || findings.iter().any(|f| f.contains(needle)));
        report.out(format!(
            "  selftest {} {name}: {}",
            mark(ok),
            if failed { "refused" } else { "accepted" }
        ));
        if !ok {
            bad += 1;
            for f in findings {
                report.err(format!("      {f}"));
            }
        }
    }
    for (src, want, err) in PIN_ROWS {
        let ok = match read_pin(src) {
            Ok(got) => want.is_some_and(|w| w == got),
            Err(e) => err.is_some_and(|needle| e.contains(needle)),
        };
        let first = py::splitlines(src).first().copied().unwrap_or("");
        report.out(format!(
            "  selftest {} pin reader: {}",
            mark(ok),
            py_str(first)
        ));
        if !ok {
            bad += 1;
        }
    }
    for (name, sources, pins, needle) in rust_rows() {
        let findings = grade_rust(&sources, pins, pin);
        let ok = match needle {
            None => findings.is_empty(),
            Some(needle) => findings.iter().any(|f| f.contains(needle)),
        };
        report.out(format!("  selftest {} rust constant: {name}", mark(ok)));
        if !ok {
            bad += 1;
            for f in findings {
                report.err(format!("      {f}"));
            }
        }
    }
    match census.and_then(|text| read_pin(&text)) {
        Ok(_) => report.out("  selftest ok   tracked constant is readable"),
        Err(e) => {
            report.err(format!("  selftest BAD  tracked constant unreadable: {e}"));
            bad += 1;
        }
    }
    if bad > 0 {
        report.err(format!(
            "  claude-md-upstream-pin selftest FAIL: {bad} row(s)"
        ));
        report.code = 1;
        return report;
    }
    report.out("  claude-md-upstream-pin selftest: every row held");
    report
}

impl Gate for ClaudeMdUpstreamPin {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify claude_md_upstream_pin_gate")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn check(&self, cx: &Context) -> Report {
        match cx.corpus() {
            Ok(corpus) => check(corpus, cx.root()),
            Err(e) => Report::refused(format!(
                "  claude-md-upstream-pin FAIL: cannot read an input ({e})"
            )),
        }
    }

    fn selftest(&self, cx: &Context) -> Report {
        let census = cx
            .corpus()
            .map_err(|e| e.to_string())
            .and_then(|corpus| read_text(corpus, cx.root(), CENSUS));
        selftest_over(census)
    }

    /// The script's own argv reading: exactly one of `--check` and `--selftest`.
    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match argv {
            [mode] if mode == "--check" => self.check(cx),
            [mode] if mode == "--selftest" => self.selftest(cx),
            _ => {
                let mut report = Report::refused(
                    "usage: wz-verify claude_md_upstream_pin_gate --check | --selftest (a mode is \
                     required; there is no default)",
                );
                report.code = 2;
                report
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        check, doc_rows, grade, grade_rust, read_pin, rust_rows, selftest_over,
        ClaudeMdUpstreamPin, CENSUS, PIN_ROWS,
    };
    use crate::gate::{Context, Gate};
    use std::path::{Path, PathBuf};
    use wz_corpus::Corpus;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "claude_md_upstream_pin_gate");
    }

    #[test]
    fn claude_md_upstream_pin_gate_grades_every_document_row() {
        for (name, document, should_fail, needle) in doc_rows() {
            let findings = grade(&document, "1.10.1");
            assert_eq!(!findings.is_empty(), should_fail, "{name}: {findings:?}");
            if should_fail {
                assert!(
                    findings.iter().any(|f| f.contains(needle)),
                    "{name}: {findings:?}"
                );
            }
        }
    }

    #[test]
    fn claude_md_upstream_pin_gate_reads_the_constant_and_refuses_each_shape() {
        for (src, want, err) in PIN_ROWS {
            match read_pin(src) {
                Ok(got) => assert_eq!(Some(got.as_str()), *want, "{src}"),
                Err(e) => assert!(err.is_some_and(|n| e.contains(n)), "{src}: {e}"),
            }
        }
    }

    #[test]
    fn claude_md_upstream_pin_gate_grades_every_rust_row() {
        for (name, sources, pins, needle) in rust_rows() {
            let findings = grade_rust(&sources, pins, "1.10.1");
            match needle {
                None => assert!(findings.is_empty(), "{name}: {findings:?}"),
                Some(n) => assert!(
                    findings.iter().any(|f| f.contains(n)),
                    "{name}: {findings:?}"
                ),
            }
        }
    }

    #[test]
    fn claude_md_upstream_pin_gate_selftest_holds_every_row() {
        let report = selftest_over(Ok("UPSTREAM_VERSION = \"1.10.2\"\n".to_string()));
        assert_eq!(report.code, 0, "{}", report.stderr);
        assert_eq!(report.stdout.lines().count(), 9 + 6 + 7 + 2);
        assert!(report
            .stdout
            .ends_with("  claude-md-upstream-pin selftest: every row held\n"));
    }

    #[test]
    fn claude_md_upstream_pin_gate_checks_a_tree() {
        let tree = |claude: &str, rust: &str| {
            Corpus::in_memory([
                (CENSUS, "UPSTREAM_VERSION: str = \"1.10.2\"\n".to_string()),
                ("CLAUDE.md", claude.to_string()),
                (
                    crate::pylib::config_reader_source::ZENOH_CONFIG_RS,
                    rust.to_string(),
                ),
            ])
        };
        let good = "## External references\n\n- **Zenoh** `UPSTREAM_VERSION` (1.10.2)\n";
        let rust = "pub const ZENOH_LAYOUT_VERSION: &'static str = \"1.10.2\";\n";
        let report = check(&tree(good, rust), Path::new("/r"));
        assert_eq!(
            (report.code, report.stdout.as_str()),
            (
                0,
                "  claude-md-upstream-pin: CLAUDE.md and 1 Rust constant(s) state 1.10.2, the \
                 enforced pin\n"
            )
        );
        let report = check(
            &tree(good, "pub const ZENOH_LAYOUT_VERSION: &str = \"1.9.0\";\n"),
            Path::new("/r"),
        );
        assert_eq!(report.code, 1);
        assert!(report
            .stderr
            .contains("states 1.9.0 but the tree enforces 1.10.2"));
        let missing = Corpus::in_memory([("CLAUDE.md", good)]);
        let report = check(&missing, Path::new("/r"));
        assert_eq!(
            report.stderr,
            "  claude-md-upstream-pin FAIL: cannot read an input ([Errno 2] No such file or \
             directory: '/r/scripts/lib/upstream_feature_census.py')\n"
        );
    }

    #[test]
    fn claude_md_upstream_pin_gate_refuses_any_argv_but_one_mode() {
        let cx = Context::new(PathBuf::from("/nonexistent"));
        let report = ClaudeMdUpstreamPin.main(&cx, &["--check".to_string(), "--x".to_string()]);
        assert_eq!(report.code, 2);
        assert!(report
            .stderr
            .starts_with("usage: wz-verify claude_md_upstream_pin_gate --check"));
    }
}
