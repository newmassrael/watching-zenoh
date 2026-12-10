// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `expired-blocker`: a comment that states a blocker which has expired.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! expired_blocker_lint`. It is the port of the script of the same name, whose output it gave byte
//! for byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! A comment does not state a blocker that has expired. A comment line of a C ABI crate is a
//! finding when it asserts, in one of [`ABSENCE_PATTERNS`], that a backticked `z_*` / `ze_*` /
//! `zc_*` / `zp_*` identifier does not exist, and the same crate defines it (an export, a `pub
//! struct` or `pub type`, or a `pub const`); both halves are required, and a line carrying a
//! [`RETIRED_MARKERS`] phrase is a note about a retired blocker and is skipped.
//!
//! # Differences from the script
//! 1. The files are the corpus's `.rs` files under each crate's `src`, where the script globs
//!    the disk: an untracked file there is read (and counted) by the script only.
//! 2. `re.I` is spelled as an inline `(?i)`, which the engine applies with Unicode simple case
//!    folding as Python does.
//! 3. A file that is not UTF-8 is read with replacement, where the script dies with a traceback.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use wz_corpus::py::{splitlines, strip, universal_newlines};
use wz_corpus::pyre::{self, Re};
use wz_corpus::{Corpus, SourceFile};

use crate::gate::{Context, Gate, Origin, Reads, Report};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &[],
};

/// The crates whose comments this walks.
const CRATES: [&str; 3] = [
    "crates/wz-capi-c/src",
    "crates/wz-capi-pico/src",
    "crates/wz-capi-core/src",
];

/// The identifier, in backticks, possibly with a trailing `*` wildcard.
macro_rules! ident {
    () => {
        r"`((?:z|ze|zc|zp)_[A-Za-z0-9_]*\*?)`"
    };
}

/// Negative-existence phrasings, each binding the identifier as the thing claimed absent.
pub const ABSENCE_PATTERNS: [&str; 8] = [
    concat!(
        ident!(),
        r"\s*(?:/\s*",
        ident!(),
        r"\s*)?(?:family\s+)?(?:is|are)\s+not\s+declared"
    ),
    concat!(ident!(), r"\s*(?:family\s+)?(?:is|are)\s+not\s+exported"),
    concat!(ident!(), r"\s*(?:family\s+)?does\s+not\s+exist"),
    concat!(
        ident!(),
        r"\s*(?:family\s+)?(?:is|are)\s+absent\s+from\s+this\s+crate"
    ),
    concat!(r"no\s+exported\s+", ident!()),
    concat!(r"does\s+not\s+(?:declare|export)\s+", ident!()),
    concat!(r"there\s+is\s+no\s+", ident!()),
    concat!(r"this\s+crate\s+(?:does\s+not|never)\s+\w+\s+", ident!()),
];

/// A line that records a retired blocker is not a line that states one.
pub const RETIRED_MARKERS: [&str; 7] = [
    r"\bexpired\b",
    r"\buntrue\b",
    r"\bno longer\b",
    r"\bwas carried\b",
    r"\bstated reason\b",
    r"\bused to\b",
    r"\bwhich was already false\b",
];

static DEFINITION_RES: LazyLock<Vec<Re>> = LazyLock::new(|| {
    [
        r#"^\s*pub (?:unsafe )?extern "C" fn (\w+)"#,
        r"^\s*pub struct (\w+)",
        r"^\s*pub type (\w+)",
        r"^\s*pub const (\w+)",
        r"^\s*pub enum (\w+)",
    ]
    .iter()
    .map(|p| Re::new(p, pyre::M))
    .collect()
});
static MACRO_EXPORT: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^\s{4}((?:z|ze|zc|zp)_\w+) =>", pyre::M));
static Z_NAME: LazyLock<Re> = LazyLock::new(|| Re::new(r"^(?:z|ze|zc|zp)_", pyre::NONE));
static COMMENT_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^\s*(?://[/!]?|\*)\s?(.*)$", pyre::NONE));
/// Each absence pattern, compiled, with the number of identifiers it binds (`len(hit.groups())`).
static ABSENCE: LazyLock<Vec<(Re, usize)>> = LazyLock::new(|| {
    ABSENCE_PATTERNS
        .iter()
        .map(|p| {
            let groups = p.matches(ident!()).count();
            (Re::new(&format!("(?i){p}"), pyre::NONE), groups)
        })
        .collect()
});
static RETIRED: LazyLock<Vec<Re>> = LazyLock::new(|| {
    RETIRED_MARKERS
        .iter()
        .map(|p| Re::new(&format!("(?i){p}"), pyre::NONE))
        .collect()
});

/// One crate's sources, with their texts, in the order `sorted(rglob)` gives.
fn crate_sources<'c>(
    corpus: &'c Corpus,
    crate_dir: &str,
) -> Result<Vec<(&'c str, String)>, String> {
    corpus
        .rust_sources(crate_dir)
        .into_iter()
        .map(|file: &SourceFile| {
            let text = file.text().map_err(|e| format!("{}: {e}", file.path()))?;
            Ok((file.path(), universal_newlines(text)))
        })
        .collect()
}

/// Every `z_*`-shaped name this crate defines.
fn crate_definitions(sources: &[(&str, String)]) -> BTreeSet<String> {
    let mut names: BTreeSet<String> = BTreeSet::new();
    for (_, text) in sources {
        for pattern in DEFINITION_RES.iter() {
            names.extend(pattern.findall(text));
        }
    }
    for (_, text) in sources {
        names.extend(MACRO_EXPORT.findall(text));
    }
    names.retain(|n| Z_NAME.is_match(n));
    names
}

/// Whether the crate defines `name`, honouring a trailing `*` wildcard.
fn is_defined(name: &str, defined: &BTreeSet<String>) -> bool {
    match name.strip_suffix('*') {
        Some(prefix) => defined.iter().any(|d| d.starts_with(prefix)),
        None => defined.contains(name),
    }
}

/// One finding: file, line, identifier, the comment's body.
type Finding = (String, usize, String, String);

fn scan_crate(sources: &[(&str, String)]) -> Vec<Finding> {
    let defined = crate_definitions(sources);
    let mut out = Vec::new();
    for (rel, text) in sources {
        for (index, raw) in splitlines(text).into_iter().enumerate() {
            let Some(m) = COMMENT_RE.match_(raw) else {
                continue;
            };
            let body = m.g(1);
            if RETIRED.iter().any(|p| p.is_match(body)) {
                continue;
            }
            for (pattern, groups) in ABSENCE.iter() {
                for hit in pattern.finditer(body) {
                    for group in 1..=*groups {
                        if let Some(ident) = hit.get(group).filter(|i| !i.is_empty()) {
                            if is_defined(ident, &defined) {
                                out.push((
                                    rel.to_string(),
                                    index + 1,
                                    ident.to_string(),
                                    strip(body).to_string(),
                                ));
                            }
                        }
                    }
                }
            }
        }
    }
    out
}

fn run(corpus: &Corpus) -> Report {
    let mut findings = Vec::new();
    let mut scanned = 0;
    for crate_dir in CRATES {
        if !corpus
            .files()
            .iter()
            .any(|f| f.path().starts_with(&format!("{crate_dir}/")))
        {
            return Report::refused(format!(
                "expired-blocker: {crate_dir} is missing \u{2014} the lint cannot report green on a \
                 tree it did not read"
            ));
        }
        let sources = match crate_sources(corpus, crate_dir) {
            Ok(sources) => sources,
            Err(e) => return Report::refused(format!("expired-blocker: {e}")),
        };
        scanned += sources.len();
        findings.extend(scan_crate(&sources));
    }
    let mut report = Report::default();
    if findings.is_empty() {
        report.out(format!(
            "expired-blocker lint: {scanned} file(s), 0 expired blocker(s)"
        ));
        return report;
    }
    report.out(format!(
        "expired-blocker lint: {} comment(s) assert the ABSENCE of something this crate now \
         DEFINES:",
        findings.len()
    ));
    for (rel, lineno, ident, body) in &findings {
        report.out(format!(
            "  {rel}:{lineno}  `{ident}` exists \u{2014} {body}"
        ));
    }
    report.out("");
    report.out(
        "  Each of these is a stated blocker that has expired. Either the work it was blocking is \
         now unblocked, or the sentence is misleading and should say what it means. Rewrite the \
         comment in the same commit either way.",
    );
    report.code = 1;
    report
}

/// The gate.
pub struct ExpiredBlockerLint;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &ExpiredBlockerLint;

impl Gate for ExpiredBlockerLint {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify expired_blocker_lint")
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
            Ok(corpus) => run(corpus),
            Err(e) => Report::refused(format!("expired-blocker: {e}")),
        }
    }

    /// The script has no selftest; its fixtures are this file's tests, and the check stands in.
    fn selftest(&self, cx: &Context) -> Report {
        self.check(cx)
    }

    /// The script reads no argument.
    fn main(&self, cx: &Context, _argv: &[String]) -> Report {
        self.check(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "expired_blocker_lint");
    }

    fn sources(items: &[(&'static str, &str)]) -> Vec<(&'static str, String)> {
        items.iter().map(|(p, t)| (*p, t.to_string())).collect()
    }

    #[test]
    fn expired_blocker_lint_finds_an_absence_claim_about_a_defined_name() {
        let crate_files = sources(&[(
            "crates/wz-capi-c/src/lib.rs",
            "pub struct z_source_info_t;\n\
             // `z_source_info_t` Is Not Declared by this crate\n\
             // `z_missing_t` is not declared\n\
             // `z_source_info_t` is not declared (expired)\n\
             /// there is no `z_source_*` yet\n\
             macro_rules! m {\n    z_macro_made => x,\n}\n\
             // no exported `z_macro_made`\n",
        )]);
        let found = scan_crate(&crate_files);
        let lines: Vec<(usize, &str)> = found.iter().map(|f| (f.1, f.2.as_str())).collect();
        assert_eq!(
            lines,
            vec![
                (2, "z_source_info_t"),
                (5, "z_source_*"),
                (9, "z_macro_made")
            ]
        );
    }

    #[test]
    fn expired_blocker_lint_reads_both_identifiers_of_a_pair() {
        let crate_files = sources(&[(
            "crates/wz-capi-c/src/lib.rs",
            "pub type z_b_t = u8;\n// `z_a_t` / `z_b_t` are not declared\n",
        )]);
        let found = scan_crate(&crate_files);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].2, "z_b_t");
    }

    #[test]
    fn expired_blocker_lint_refuses_a_crate_it_cannot_read() {
        let corpus = Corpus::in_memory([("crates/wz-capi-c/src/lib.rs", "")]);
        let report = run(&corpus);
        assert_eq!(report.code, 1);
        assert!(report
            .stderr
            .starts_with("expired-blocker: crates/wz-capi-pico/src is missing"));
    }

    #[test]
    fn expired_blocker_lint_counts_the_files_it_read() {
        let corpus = Corpus::in_memory([
            ("crates/wz-capi-c/src/lib.rs", "fn a() {}\n"),
            ("crates/wz-capi-pico/src/lib.rs", "fn a() {}\n"),
            ("crates/wz-capi-core/src/lib.rs", "fn a() {}\n"),
            ("crates/wz-capi-core/src/b.rs", "fn b() {}\n"),
        ]);
        assert_eq!(
            run(&corpus).stdout,
            "expired-blocker lint: 4 file(s), 0 expired blocker(s)\n"
        );
    }
}
