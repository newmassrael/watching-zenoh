// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `verdict-reason lint`: every `VerdictReason` variant arrives with a wire name, a doc comment
//! and a test that names it.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! verdict_reason_lint`. It is the port of the script of the same name, whose output it gave byte
//! for byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! Every `VerdictReason` variant arrives with a wire name, a doc comment and a test that names it.
//! The variants are read from the enum's own declaration, never listed; each must have an arm in
//! `name()`, a doc comment, and a `#[test]` body in the workspace that names
//! `VerdictReason::<Variant>`, read after comments and string literals are blanked. A variant
//! missing any of the three is a finding.
//!
//! # Differences from the script
//!
//! 1. The files walked are the corpus's `.rs` files under `crates/` (tracked, and untracked
//!    files git does not ignore), where the script's `rglob` walks the disk and so also reads a
//!    `.rs` file git ignores outside a `target` directory.
//! 2. The declaration is read as UTF-8 with an invalid sequence replaced, where the script's
//!    strict read ends it with a traceback.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use wz_corpus::py;
use wz_corpus::pyre::{self, Re};
use wz_corpus::Corpus;

use crate::gate::{Context, Gate, Origin, Reads, Report};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &["crates"],
    env: &[],
    outside: &[],
};

/// The declaration the population is read out of.
pub const ENUM_FILE: &str = "crates/wz-capture/src/report.rs";
pub const ENUM_NAME: &str = "VerdictReason";

/// Below these the scan read the wrong tree and must not report OK.
pub const MIN_FILES: usize = 40;
pub const MIN_VARIANTS: usize = 20;

static ENUM_OPEN: LazyLock<Re> =
    LazyLock::new(|| Re::new(&format!(r"^\s*pub enum {ENUM_NAME}\s*\{{\s*$"), pyre::M));
static VARIANT: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^\s{4}([A-Z]\w*)\s*(?:,|\{|\()", pyre::NONE));
static NAME_ARM: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#"^\s*Self::(\w+)\s*=>\s*"([a-z0-9_]+)"\s*,\s*$"#, pyre::M));
static TEST_ATTR: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\s*#\[test\]\s*$", pyre::NONE));
static FN_OPEN: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^\s*(?:async\s+)?fn\s+(\w+)\s*\(", pyre::NONE));
static QUALIFIED: LazyLock<Re> =
    LazyLock::new(|| Re::new(&format!(r"{ENUM_NAME}::(\w+)"), pyre::NONE));

/// The position of `needle` in `hay` at or after `from`, as `str.find` gives it.
fn find(hay: &[char], needle: &[char], from: usize) -> Option<usize> {
    if needle.len() > hay.len() {
        return None;
    }
    (from..=hay.len() - needle.len()).find(|&at| hay[at..at + needle.len()] == *needle)
}

/// `seg` with every character but a newline made a space, so offsets survive.
fn blank(out: &mut String, seg: &[char]) {
    out.extend(seg.iter().map(|&c| if c == '\n' { '\n' } else { ' ' }));
}

/// `text` with its comments and the content of its string literals blanked, keeping its lines.
pub fn mask(text: &str) -> String {
    let t: Vec<char> = text.chars().collect();
    let n = t.len();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < n {
        let c = t[i];
        let next = t.get(i + 1).copied();
        if c == '/' && next == Some('/') {
            let j = find(&t, &['\n'], i).unwrap_or(n);
            blank(&mut out, &t[i..j]);
            i = j;
        } else if c == '/' && next == Some('*') {
            let j = find(&t, &['*', '/'], i + 2).map_or(n, |j| j + 2);
            blank(&mut out, &t[i..j]);
            i = j;
        } else if c == 'r' && matches!(next, Some('#' | '"')) {
            let mut k = i + 1;
            while k < n && t[k] == '#' {
                k += 1;
            }
            if k < n && t[k] == '"' {
                let close: Vec<char> = std::iter::once('"')
                    .chain(std::iter::repeat_n('#', k - i - 1))
                    .collect();
                let j = find(&t, &close, k + 1).map_or(n, |j| j + close.len());
                blank(&mut out, &t[i..j]);
                i = j;
            } else {
                out.push(c);
                i += 1;
            }
        } else if c == '"' {
            let mut j = i + 1;
            while j < n {
                if t[j] == '\\' {
                    j += 2;
                    continue;
                }
                if t[j] == '"' {
                    j += 1;
                    break;
                }
                j += 1;
            }
            // An escape at the very end steps past it; the slice stops at the end, as Python's.
            blank(&mut out, &t[i..j.min(n)]);
            i = j;
        } else {
            out.push(c);
            i += 1;
        }
    }
    out
}

/// The variants in declaration order and each one's wire name, read out of the declaration.
pub fn declared(source: &str) -> (Vec<String>, BTreeMap<String, String>) {
    let Some(opened) = ENUM_OPEN.search(source) else {
        return (Vec::new(), BTreeMap::new());
    };
    let mut variants = Vec::new();
    for line in py::splitlines(&source[opened.end()..]) {
        if line.starts_with('}') {
            break;
        }
        if let Some(hit) = VARIANT.match_(line) {
            variants.push(hit.g(1).to_string());
        }
    }
    let wire = NAME_ARM
        .finditer(source)
        .iter()
        .map(|m| (m.g(1).to_string(), m.g(2).to_string()))
        .collect();
    (variants, wire)
}

/// The variants whose declaration has no `///` line directly above it, read from the raw source.
pub fn undocumented(source: &str, variants: &[String]) -> Vec<String> {
    let lines = py::splitlines(source);
    let start = ENUM_OPEN
        .search(source)
        .map_or(0, |opened| source[..opened.end()].matches('\n').count());
    let mut missing = Vec::new();
    for at in start..lines.len() {
        if lines[at].starts_with('}') {
            break;
        }
        let Some(hit) = VARIANT.match_(lines[at]) else {
            continue;
        };
        if !variants.iter().any(|v| v == hit.g(1)) {
            continue;
        }
        let above = if at > 0 { py::strip(lines[at - 1]) } else { "" };
        if !above.starts_with("///") {
            missing.push(hit.g(1).to_string());
        }
    }
    missing
}

/// What the walk of the test bodies found: each variant's binding tests, the tests walked and
/// the files read.
#[derive(Debug, Default)]
pub struct Bindings {
    pub bound: BTreeMap<String, Vec<String>>,
    pub tests_seen: usize,
    pub scanned: usize,
}

/// Every `#[test]` body of one file, walked over its masked text.
pub fn bind_file(bindings: &mut Bindings, rel: &str, raw: &str) {
    let masked = mask(raw);
    let walkable = py::splitlines(&masked);
    let mut i = 0;
    while i < walkable.len() {
        if TEST_ATTR.match_(walkable[i]).is_none() {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        while j < walkable.len() && FN_OPEN.match_(walkable[j]).is_none() {
            j += 1;
        }
        let Some(open) = walkable.get(j).and_then(|line| FN_OPEN.match_(line)) else {
            break;
        };
        let name = open.g(1).to_string();
        let mut depth: i64 = 0;
        let mut opened = false;
        let mut k = j;
        while k < walkable.len() {
            let code = walkable[k];
            depth += code.matches('{').count() as i64 - code.matches('}').count() as i64;
            opened = opened || code.contains('{');
            if opened && depth <= 0 {
                break;
            }
            k += 1;
        }
        bindings.tests_seen += 1;
        let body = walkable[j..(k + 1).min(walkable.len())].join("\n");
        i = k + 1;
        for m in QUALIFIED.finditer(&body) {
            bindings
                .bound
                .entry(m.g(1).to_string())
                .or_default()
                .push(format!("{rel}::{name}"));
        }
    }
}

/// The walk over every `.rs` file under `crates/` outside a `target` directory.
pub fn test_bindings(corpus: &Corpus) -> wz_corpus::Result<Bindings> {
    let mut bindings = Bindings::default();
    for file in corpus.rust_sources("crates") {
        if file.path().split('/').any(|part| part == "target") {
            continue;
        }
        bindings.scanned += 1;
        bind_file(&mut bindings, file.path(), file.text()?);
    }
    Ok(bindings)
}

/// The run over a corpus: what it prints and its exit code.
pub fn run(corpus: &Corpus) -> Report {
    let source = match corpus.text(ENUM_FILE) {
        Ok(Some(source)) => source,
        Ok(None) => {
            return Report::refused(format!(
                "verdict-reason lint: FAIL — {ENUM_FILE} is not there. The population is READ \
                 from it, so a scan that cannot find it has nothing to check and must not report \
                 OK."
            ))
        }
        Err(e) => return Report::refused(format!("verdict-reason lint: FAIL — {e}")),
    };
    let (variants, wire) = declared(source);
    if variants.len() < MIN_VARIANTS {
        return Report::refused(format!(
            "verdict-reason lint: FAIL — read {} variant(s) of `{ENUM_NAME}`, fewer than the \
             {MIN_VARIANTS} this enum has had since R311y716. Either the declaration changed \
             shape (a variant with fields opens differently) and this scan is now blind, or the \
             scan is wrong. A gate that lost its population must not pass.",
            variants.len()
        ));
    }

    let mut failures: Vec<String> = Vec::new();
    for v in variants.iter().filter(|v| !wire.contains_key(*v)) {
        failures.push(format!(
            "  `{ENUM_NAME}::{v}` has no arm in `name()` — its wire name is what the export and \
             `wz-replay --alert` publish"
        ));
    }
    let mut seen: BTreeMap<&str, &str> = BTreeMap::new();
    for v in &variants {
        let Some(n) = wire.get(v) else {
            continue;
        };
        if let Some(first) = seen.get(n.as_str()) {
            failures.push(format!(
                "  `{ENUM_NAME}::{v}` and `{ENUM_NAME}::{first}` both export the wire name `{n}` \
                 — a consumer cannot tell them apart"
            ));
        }
        seen.insert(n, v);
    }
    for v in undocumented(source, &variants) {
        failures.push(format!(
            "  `{ENUM_NAME}::{v}` has no doc comment — the doc is the only place a reader learns \
             what this leg of the verdict means"
        ));
    }

    let bindings = match test_bindings(corpus) {
        Ok(bindings) => bindings,
        Err(e) => return Report::refused(format!("verdict-reason lint: FAIL — {e}")),
    };
    if bindings.scanned < MIN_FILES {
        return Report::refused(format!(
            "verdict-reason lint: FAIL — scanned {} file(s) under crates/, fewer than the \
             {MIN_FILES} this tree has. A checker that found nothing to read must not report OK.",
            bindings.scanned
        ));
    }
    if bindings.tests_seen == 0 {
        return Report::refused(
            "verdict-reason lint: FAIL — no `#[test]` body was walked at all. Every variant would \
             then be reported unbound, and a gate that reports the vacuous case as a finding \
             hides the real one.",
        );
    }
    let bound: BTreeSet<&str> = bindings.bound.keys().map(String::as_str).collect();
    for v in variants.iter().filter(|v| !bound.contains(v.as_str())) {
        failures.push(format!(
            "  `{ENUM_NAME}::{v}` is named by no test — no `#[test]` body mentions \
             `{ENUM_NAME}::{v}`. R311y715 measured what an unbound leg costs: severing it left \
             every test green"
        ));
    }

    let mut report = Report::default();
    if !failures.is_empty() {
        report.code = 1;
        report.err("verdict-reason lint: FAIL");
        for line in &failures {
            report.err(line);
        }
        report.err(format!(
            "\n`{ENUM_NAME}` is the SSOT for what `complete: false` means. A variant\nwithout a \
             name is invisible to every consumer; without a doc, unreadable;\nwithout a test, \
             ungated — which is the state R311y715 found nine legs in."
        ));
        return report;
    }
    report.out(format!(
        "verdict-reason lint: OK ({} `{ENUM_NAME}` variant(s), each named, documented and bound \
         by a test; {} test(s) over {} file(s))",
        variants.len(),
        bindings.tests_seen,
        bindings.scanned
    ));
    report
}

/// The gate.
pub struct VerdictReasonLint;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &VerdictReasonLint;

impl Gate for VerdictReasonLint {
    fn origin(&self) -> Origin {
        Origin::Script("scripts/lib/verdict_reason_lint.py")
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
            Ok(corpus) => run(corpus),
            Err(e) => Report::refused(format!("verdict-reason lint: FAIL — {e}")),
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
    use super::{bind_file, declared, mask, run, undocumented, Bindings, ENUM_FILE, MIN_FILES};
    use wz_corpus::Corpus;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "verdict_reason_lint");
    }

    /// A declaration of `count` variants, each documented and named.
    fn declaration(count: usize) -> String {
        let mut s = String::from("/// The legs.\npub enum VerdictReason {\n");
        for i in 0..count {
            s.push_str(&format!("    /// Leg {i}.\n    Leg{i},\n"));
        }
        s.push_str("}\n\nimpl VerdictReason {\n    pub fn name(self) -> &'static str {\n        match self {\n");
        for i in 0..count {
            s.push_str(&format!("            Self::Leg{i} => \"leg_{i}\",\n"));
        }
        s.push_str("        }\n    }\n}\n");
        s
    }

    /// A tree of `files` Rust files whose first holds a test naming each of `count` variants.
    fn tree(source: String, count: usize, files: usize) -> Vec<(String, String)> {
        let mut test = String::from("#[test]\nfn names_every_leg() {\n");
        for i in 0..count {
            test.push_str(&format!("    let _ = VerdictReason::Leg{i};\n"));
        }
        test.push_str("}\n");
        let mut out = vec![(ENUM_FILE.to_string(), source)];
        out.push(("crates/a/src/tests.rs".to_string(), test));
        for i in 0..files.saturating_sub(2) {
            out.push((format!("crates/b/src/f{i}.rs"), String::new()));
        }
        out
    }

    #[test]
    fn verdict_reason_lint_passes_a_named_documented_bound_enum() {
        let report = run(&Corpus::in_memory(tree(declaration(20), 20, MIN_FILES)));
        assert_eq!(report.code, 0, "{}", report.stderr);
        assert_eq!(
            report.stdout,
            "verdict-reason lint: OK (20 `VerdictReason` variant(s), each named, documented and bound by a test; 1 test(s) over 40 file(s))\n"
        );
    }

    #[test]
    fn verdict_reason_lint_refuses_each_missing_obligation() {
        let source = declaration(21)
            .replace("    /// Leg 3.\n", "")
            .replace("            Self::Leg5 => \"leg_5\",\n", "")
            .replace("\"leg_7\"", "\"leg_6\"");
        let report = run(&Corpus::in_memory(tree(source, 20, MIN_FILES)));
        assert_eq!(report.code, 1);
        let lines: Vec<&str> = report.stderr.lines().collect();
        assert_eq!(lines[0], "verdict-reason lint: FAIL");
        assert!(lines[1].starts_with("  `VerdictReason::Leg5` has no arm in `name()`"));
        assert!(lines[2].starts_with(
            "  `VerdictReason::Leg7` and `VerdictReason::Leg6` both export the wire name `leg_6`"
        ));
        assert!(lines[3].starts_with("  `VerdictReason::Leg3` has no doc comment"));
        assert!(lines[4].starts_with("  `VerdictReason::Leg20` is named by no test"));
        assert!(report.stderr.ends_with("found nine legs in.\n"));
    }

    #[test]
    fn verdict_reason_lint_refuses_a_lost_population() {
        let report = run(&Corpus::in_memory(tree(declaration(19), 19, MIN_FILES)));
        assert!(report
            .stderr
            .starts_with("verdict-reason lint: FAIL — read 19 variant(s) of `VerdictReason`"));
        let report = run(&Corpus::in_memory(tree(declaration(20), 20, MIN_FILES - 1)));
        assert!(report
            .stderr
            .starts_with("verdict-reason lint: FAIL — scanned 39 file(s) under crates/"));
        let mut files = tree(declaration(20), 20, MIN_FILES);
        files[1].1 = files[1].1.replace("#[test]", "#[cfg(test)]");
        let report = run(&Corpus::in_memory(files));
        assert!(report
            .stderr
            .starts_with("verdict-reason lint: FAIL — no `#[test]` body was walked"));
        let report = run(&Corpus::in_memory(vec![("crates/a.rs", "")]));
        assert_eq!(report.code, 1);
        assert!(report.stderr.starts_with(
            "verdict-reason lint: FAIL — crates/wz-capture/src/report.rs is not there."
        ));
    }

    #[test]
    fn verdict_reason_lint_does_not_bind_through_a_comment_or_a_literal() {
        let mut b = Bindings::default();
        bind_file(
            &mut b,
            "crates/a/src/t.rs",
            "#[test]\nfn t() {\n    // VerdictReason::InComment\n    let s = \"{ VerdictReason::InString\";\n    let r = r#\"VerdictReason::InRaw\"#;\n    /* VerdictReason::InBlock */\n    VerdictReason::InCode;\n}\n#[test]\nfn u() { VerdictReason::Second }\n",
        );
        assert_eq!(b.tests_seen, 2);
        let names: Vec<&str> = b.bound.keys().map(String::as_str).collect();
        assert_eq!(names, ["InCode", "Second"]);
        assert_eq!(b.bound["Second"], ["crates/a/src/t.rs::u"]);
    }

    #[test]
    fn verdict_reason_lint_masks_and_keeps_lines() {
        assert_eq!(
            mask("a // b\n\"x\\\"y\" r##\"z\"##c"),
            "a     \n               c"
        );
        assert_eq!(mask("\"open"), "     ");
        assert_eq!(mask("/* a\nb"), "    \n ");
        assert_eq!(mask("r#x"), "r#x");
    }

    #[test]
    fn verdict_reason_lint_reads_the_declaration() {
        let source = "pub enum VerdictReason {\n    A,\n    B { x: u8 },\n     C,\n    D(u8),\n}\n    E,\nSelf::A => \"a\",\n";
        let (variants, wire) = declared(source);
        assert_eq!(variants, ["A", "B", "D"]);
        assert_eq!(wire.get("A").map(String::as_str), Some("a"));
        assert_eq!(undocumented(source, &variants), ["A", "B", "D"]);
        assert_eq!(declared("pub enum Other {\n    A,\n}\n").0.len(), 0);
    }
}
