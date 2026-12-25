// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `solo-plane-page lint`: every report plane of the capture crate appears alone on some page.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! solo_plane_page_lint`. It is the port of the script of the same name, whose output it gave byte
//! for byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! Every report plane of the capture crate appears alone on some page: a test with two sufficient
//! causes gates neither, so each plane must be attached by itself to at least one report page in a
//! test. The plane set is read from `CaptureReport`'s own `with_*` builders, never listed, so a new
//! plane is in scope the moment it is declared; a plane with no solo page is a finding.
//!
//! # Differences from the script
//!
//! 1. The files scanned are the corpus's `crates/wz-capture/**.rs`: the tracked ones and the
//!    untracked ones git does not ignore, where the Python walks the directory.
//! 2. `report.rs` that is not UTF-8 is refused with a `FAIL` line, where the Python dies with a
//!    `UnicodeDecodeError` traceback (exit 1 in both).
//! 3. The script has no selftest and reads no argument; `--selftest` runs the check, and the
//!    named cargo tests drive the scan over fixtures.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

use crate::gate::{Context, Gate, Origin, Reads, Report};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &[],
};

const CRATE: &str = "crates/wz-capture";
const REPORT: &str = "crates/wz-capture/src/report.rs";
const ENTRY: &str = "CaptureReport::of(";
/// Below this the scan read the wrong root or the wrong crate.
const MIN_FILES: usize = 8;

static BUILDER: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\s*pub fn with_(\w+)\s*\(", pyre::M));
static TEST_ATTR: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\s*#\[test\]\s*$", pyre::NONE));
static FN_OPEN: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^\s*(?:async\s+)?fn\s+(\w+)\s*\(", pyre::NONE));
static ATTACH: LazyLock<Re> = LazyLock::new(|| Re::new(r"\.with_(\w+)\s*\(", pyre::NONE));

/// Comment and string-literal content replaced with spaces, newlines kept.
pub fn blank_noncode(text: &str) -> String {
    let t: Vec<char> = text.chars().collect();
    let n = t.len();
    let find = |needle: &[char], from: usize| -> Option<usize> {
        (from..n.saturating_sub(needle.len() - 1)).find(|&p| t[p..p + needle.len()] == *needle)
    };
    let mut out = String::with_capacity(text.len());
    let blank = |out: &mut String, seg: &[char]| {
        out.extend(seg.iter().map(|&c| if c == '\n' { '\n' } else { ' ' }));
    };
    let mut i = 0;
    while i < n {
        let c = t[i];
        let next = t.get(i + 1).copied();
        if c == '/' && next == Some('/') {
            let j = find(&['\n'], i).unwrap_or(n);
            blank(&mut out, &t[i..j]);
            i = j;
        } else if c == '/' && next == Some('*') {
            let j = find(&['*', '/'], i + 2).map_or(n, |j| j + 2);
            blank(&mut out, &t[i..j]);
            i = j;
        } else if c == 'r' && matches!(next, Some('#' | '"')) {
            let mut k = i + 1;
            while k < n && t[k] == '#' {
                k += 1;
            }
            if k < n && t[k] == '"' {
                let mut close = vec!['"'];
                close.extend(std::iter::repeat_n('#', k - i - 1));
                let j = find(&close, k + 1).map_or(n, |j| j + close.len());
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
            let j = j.min(n);
            blank(&mut out, &t[i..j]);
            i = j;
        } else {
            out.push(c);
            i += 1;
        }
    }
    out
}

/// What the scan found: plane -> the tests attaching it alone, report tests seen, files scanned.
pub struct Scan {
    pub solo: BTreeMap<String, Vec<String>>,
    pub tests_seen: usize,
    pub scanned: usize,
}

/// The solo pages of one file's text, added to `scan`.
fn scan_file(scan: &mut Scan, file_name: &str, raw: &str) {
    let masked = blank_noncode(raw);
    let lines = py::splitlines(&masked);
    let mut i = 0;
    while i < lines.len() {
        if TEST_ATTR.match_(lines[i]).is_none() {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        while j < lines.len() && FN_OPEN.match_(lines[j]).is_none() {
            j += 1;
        }
        if j >= lines.len() {
            break;
        }
        let name = FN_OPEN.match_(lines[j]).map_or("", |m| m.g(1));
        let mut depth: i64 = 0;
        let mut opened = false;
        let mut k = j;
        let mut body: Vec<&str> = Vec::new();
        while k < lines.len() {
            let code = lines[k];
            body.push(code);
            depth += code.matches('{').count() as i64 - code.matches('}').count() as i64;
            opened = opened || code.contains('{');
            if opened && depth <= 0 {
                break;
            }
            k += 1;
        }
        let text = body.join("\n");
        i = k + 1;
        if !text.contains(ENTRY) {
            continue;
        }
        scan.tests_seen += 1;
        let attached: BTreeSet<String> = ATTACH.findall(&text).into_iter().collect();
        if attached.len() == 1 {
            let plane = attached.into_iter().next().unwrap_or_default();
            scan.solo
                .entry(plane)
                .or_default()
                .push(format!("{file_name}::{name}"));
        }
    }
}

/// The scan over the capture crate's files.
pub fn solo_pages(corpus: &Corpus) -> Scan {
    let mut scan = Scan {
        solo: BTreeMap::new(),
        tests_seen: 0,
        scanned: 0,
    };
    let prefix = format!("{CRATE}/");
    let mut paths: Vec<&String> = corpus
        .entries_in(&[format!("{prefix}**/*.rs")])
        .map(|(path, _)| path)
        .filter(|p| p.starts_with(&prefix) && p.ends_with(".rs"))
        .filter(|p| !p.split('/').any(|part| part == "target"))
        .collect();
    paths.sort();
    for path in paths {
        let Ok(Some(bytes)) = corpus.read(path) else {
            continue;
        };
        scan.scanned += 1;
        let raw = py::universal_newlines(&String::from_utf8_lossy(bytes));
        let file_name = path.rsplit('/').next().unwrap_or(path);
        scan_file(&mut scan, file_name, &raw);
    }
    scan
}

fn root_path(corpus: &Corpus, path: &str) -> String {
    corpus
        .root()
        .map_or(path.to_string(), |r| r.join(path).display().to_string())
}

/// The lint over a tree.
pub fn lint(corpus: &Corpus) -> Report {
    let text = match corpus.read(REPORT) {
        Ok(Some(bytes)) => match std::str::from_utf8(bytes) {
            Ok(text) => py::universal_newlines(text),
            Err(e) => {
                return Report::refused(format!(
                    "solo-plane-page lint: FAIL — {REPORT} is not UTF-8 ({e})"
                ))
            }
        },
        _ => {
            return Report::refused(format!(
                "solo-plane-page lint: FAIL — {} is not there. The plane set is READ from it, so a scan that cannot find it has no set to check and must not report OK.",
                root_path(corpus, REPORT)
            ))
        }
    };
    let planes: BTreeSet<String> = BUILDER.findall(&text).into_iter().collect();
    if planes.is_empty() {
        return Report::refused(format!(
            "solo-plane-page lint: FAIL — no `with_*` builder found in {REPORT}. Either the report grew a different way of attaching a plane, in which case this gate is blind and must be taught the new shape, or the scan is wrong."
        ));
    }
    let scan = solo_pages(corpus);
    if scan.scanned < MIN_FILES {
        return Report::refused(format!(
            "solo-plane-page lint: FAIL — scanned {} file(s) under {CRATE}, fewer than the {MIN_FILES} that tree has. A checker that found nothing to read must not report OK.",
            scan.scanned
        ));
    }
    if scan.tests_seen == 0 {
        return Report::refused("solo-plane-page lint: FAIL — no test builds a `CaptureReport` at all. Every plane would then be trivially uncovered, and a gate that reports the vacuous case as a finding hides the real one.");
    }
    let missing: Vec<&String> = planes
        .iter()
        .filter(|p| !scan.solo.contains_key(*p))
        .collect();
    if !missing.is_empty() {
        let mut report = Report::refused("solo-plane-page lint: FAIL");
        for p in missing {
            report.err(format!("  plane `with_{p}` appears on no page by itself"));
        }
        report.err("\nA report page that attaches two planes gates NEITHER of them: R311y618\nsevered one leg of `is_complete` and all 229 tests stayed green, because\nthe other plane on the same page already produced the verdict.\nAdd a test that builds `CaptureReport::of` with this plane and no other.");
        return report;
    }
    let detail: Vec<String> = planes
        .iter()
        .map(|p| format!("{p}={}", scan.solo[p].len()))
        .collect();
    let mut report = Report::default();
    report.out(format!(
        "solo-plane-page lint: OK ({} report plane(s), each on a page by itself: {}; {} report test(s) over {} file(s))",
        planes.len(),
        detail.join(", "),
        scan.tests_seen,
        scan.scanned
    ));
    report
}

/// The gate.
pub struct SoloPlanePage;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &SoloPlanePage;

impl Gate for SoloPlanePage {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify solo_plane_page_lint")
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
            Ok(corpus) => lint(corpus),
            Err(e) => Report::refused(format!("solo-plane-page lint: FAIL — {e}")),
        }
    }

    fn selftest(&self, cx: &Context) -> Report {
        self.check(cx)
    }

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
        assert_eq!(super::GATE.name(), "solo_plane_page_lint");
    }

    const REPORT_RS: &str = "impl CaptureReport {\n    pub fn with_alpha(self) -> Self { self }\n    pub fn with_beta(self) -> Self { self }\n}\n";

    fn tree(tests: &str) -> Vec<(String, String)> {
        let mut files = vec![
            (REPORT.to_string(), REPORT_RS.to_string()),
            (format!("{CRATE}/tests/pages.rs"), tests.to_string()),
        ];
        for i in 0..6 {
            files.push((format!("{CRATE}/src/m{i}.rs"), String::new()));
        }
        files
    }

    fn lint_of(files: &[(String, String)]) -> Report {
        lint(&Corpus::in_memory(
            files.iter().map(|(p, t)| (p.as_str(), t.as_str())),
        ))
    }

    #[test]
    fn solo_plane_page_lint_blanks_comments_and_literals_keeping_lines() {
        let text = "a // c {\nb \"x{\\\"\" r#\"y\"}\"# /* z\n} */ d\n";
        let got = blank_noncode(text);
        assert_eq!(got.chars().count(), text.chars().count());
        assert_eq!(got.lines().count(), text.lines().count());
        assert!(!got.contains('{') && !got.contains('}'));
        assert!(got.starts_with("a ") && got.ends_with(" d\n"));
    }

    #[test]
    fn solo_plane_page_lint_passes_when_each_plane_is_alone_somewhere() {
        let tests = "#[test]\n#[cfg(feature = \"x\")]\nfn one() {\n    let s = \"{\";\n    CaptureReport::of(r).with_alpha();\n}\n#[test]\nfn two() {\n    CaptureReport::of(r).with_beta().with_beta();\n}\n#[test]\nfn both() {\n    CaptureReport::of(r).with_alpha().with_beta();\n}\n";
        let report = lint_of(&tree(tests));
        assert_eq!(report.stderr, "");
        assert_eq!(
            report.stdout,
            "solo-plane-page lint: OK (2 report plane(s), each on a page by itself: alpha=1, beta=1; 3 report test(s) over 8 file(s))\n"
        );
    }

    #[test]
    fn solo_plane_page_lint_fails_a_plane_seen_only_beside_another() {
        let tests = "#[test]\nfn one() {\n    CaptureReport::of(r).with_alpha();\n}\n#[test]\nfn both() {\n    // CaptureReport::of(r).with_beta();\n    CaptureReport::of(r).with_alpha().with_beta();\n}\n";
        let report = lint_of(&tree(tests));
        assert_eq!(report.code, 1);
        assert!(report
            .stderr
            .starts_with("solo-plane-page lint: FAIL\n  plane `with_beta` appears on no page by itself\n\nA report page"));
    }

    #[test]
    fn solo_plane_page_lint_refuses_a_thin_or_empty_population() {
        let mut files = tree("");
        let empty = lint_of(&files);
        assert!(empty
            .stderr
            .contains("no test builds a `CaptureReport` at all"));
        files.truncate(3);
        let thin = lint_of(&files);
        assert!(thin
            .stderr
            .contains("scanned 3 file(s) under crates/wz-capture"));
        let missing = lint_of(&files[1..]);
        assert!(missing.stderr.starts_with(
            "solo-plane-page lint: FAIL — crates/wz-capture/src/report.rs is not there."
        ));
    }
}
