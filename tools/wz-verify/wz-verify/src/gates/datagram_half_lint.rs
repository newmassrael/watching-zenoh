// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `datagram-half lint`: a function of the analysis crate that walks `flows()` names the datagram
//! half too.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! datagram_half_lint`. It is the port of the script of the same name, whose output it gave byte
//! for byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! A walk over the stream half of a dissection (`flows()`) must also walk the datagram half
//! (`datagram_flows()`), because a reader that forgets it produces an empty result rather than an
//! error, and an empty result reads like a capture that carried nothing. A function that names one
//! half and not the other is a finding unless it opts out with its reason. The scan says that the
//! function names the other half, not that it walks it well.
//!
//! # Differences from the script
//!
//! 1. The files scanned are the corpus's `crates/wz-analyze/**.rs` (the tracked ones), where the
//!    Python walks the directory and reads an untracked file too.
//! 2. The script reads no argument and has no selftest; any argv runs the check, as the script's
//!    does, and the named cargo tests drive the scan over fixtures.

use wz_corpus::{py, Corpus};

use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::gates::solo_plane_page_lint::blank_noncode;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &[],
};

/// The crate where the defects landed: the consumer of both halves.
const CRATE: &str = "crates/wz-analyze";
/// The stream half.
const STREAM: &str = ".flows()";
/// The datagram half.
const DATAGRAM: &str = "datagram_flows()";
/// A body that calls a helper whose name says datagram has considered the half.
const DELEGATES: &str = "datagram";
/// The in-body opt-out, read from the raw text so a comment can carry it.
const EXEMPT: &str = "DATAGRAM-HALF-NOT-APPLICABLE";
/// Below this the scan resolved the wrong root or read the wrong crate.
const MIN_FILES: usize = 2;

/// `(file, fn)` pairs.
type Sites = Vec<(String, String)>;

/// What the scan found: the functions that walk one half only, the ones exempted, files read.
pub struct Walks {
    pub offenders: Sites,
    pub exempted: Sites,
    pub scanned: usize,
}

/// The walks of one file's text, added to `walks`.
fn scan_file(walks: &mut Walks, file_name: &str, raw: &str) {
    let blanked = blank_noncode(raw);
    let masked = py::splitlines(&blanked);
    let rawlines = py::splitlines(raw);
    let mut i = 0;
    while i < masked.len() {
        let stripped = py::lstrip(masked[i]);
        if !(stripped.starts_with("fn ") || stripped.starts_with("pub fn ")) {
            i += 1;
            continue;
        }
        let head = stripped.split('(').next().unwrap_or("");
        let name = py::split_ws(head).last().copied().unwrap_or("").to_string();
        let mut depth: i64 = 0;
        let mut opened = false;
        let mut k = i;
        let mut body: Vec<&str> = Vec::new();
        let mut raw_body: Vec<&str> = Vec::new();
        while k < masked.len() {
            let code = masked[k];
            body.push(code);
            raw_body.push(rawlines.get(k).copied().unwrap_or(""));
            depth += code.matches('{').count() as i64 - code.matches('}').count() as i64;
            opened = opened || code.contains('{');
            if opened && depth <= 0 {
                break;
            }
            k += 1;
        }
        let text = body.join("\n");
        i = k + 1;
        if !text.contains(STREAM) {
            continue;
        }
        if text.contains(DATAGRAM) || text.contains(DELEGATES) {
            continue;
        }
        if raw_body.join("\n").contains(EXEMPT) {
            walks.exempted.push((file_name.to_string(), name));
            continue;
        }
        walks.offenders.push((file_name.to_string(), name));
    }
}

/// The scan over the analysis crate's files, in the order `sorted(Path.rglob)` gives them (by
/// path components).
pub fn walks(corpus: &Corpus) -> Walks {
    let mut walks = Walks {
        offenders: Vec::new(),
        exempted: Vec::new(),
        scanned: 0,
    };
    let prefix = format!("{CRATE}/");
    let mut paths: Vec<&String> = corpus
        .entries_in(&[format!("{prefix}**/*.rs")])
        .map(|(path, _)| path)
        .filter(|p| p.starts_with(&prefix) && p.ends_with(".rs"))
        .filter(|p| !p.split('/').any(|part| part == "target"))
        .collect();
    paths.sort_by(|a, b| a.split('/').cmp(b.split('/')));
    for path in paths {
        let Ok(Some(bytes)) = corpus.read(path) else {
            continue;
        };
        walks.scanned += 1;
        let raw = py::universal_newlines(&String::from_utf8_lossy(bytes));
        let file_name = path.rsplit('/').next().unwrap_or(path);
        scan_file(&mut walks, file_name, &raw);
    }
    walks
}

/// The lint over a tree.
pub fn lint(corpus: &Corpus) -> Report {
    let found = walks(corpus);
    if found.scanned < MIN_FILES {
        return Report::refused(format!(
            "datagram-half lint: FAIL — scanned {} file(s) under {CRATE}, fewer than the {MIN_FILES} that tree has. A checker that found nothing to read must not report OK.",
            found.scanned
        ));
    }
    if !found.offenders.is_empty() {
        let mut report = Report::refused("datagram-half lint: FAIL");
        for (place, name) in &found.offenders {
            report.err(format!(
                "  {place}::{name} walks flows() and never names the other half"
            ));
        }
        report.err(format!(
            "\n`Dissection::flows()` is the TCP half. A function that walks it and not\n`datagram_flows()` returns an EMPTY result over a multicast or scouting\ncapture, which reads exactly like a capture that carried nothing. This has\nshipped four times: R311y668, R311y678, R311y699, R311y700.\n\nWalk the other half, delegate to a helper whose name says `datagram`, or --\nif this function genuinely only concerns the stream half -- write\n`{EXEMPT}` in its body beside the reason."
        ));
        return report;
    }
    let note = if found.exempted.is_empty() {
        String::new()
    } else {
        format!(", {} exempted", found.exempted.len())
    };
    let mut report = Report::default();
    report.out(format!(
        "datagram-half lint: OK (every flows() walk under {CRATE} names the other half{note}; {} file(s))",
        found.scanned
    ));
    report
}

/// The gate.
pub struct DatagramHalfLint;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &DatagramHalfLint;

impl Gate for DatagramHalfLint {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify datagram_half_lint")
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
            Err(e) => Report::refused(format!("datagram-half lint: FAIL — {e}")),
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
        assert_eq!(super::GATE.name(), "datagram_half_lint");
    }

    fn lint_of(files: &[(&str, &str)]) -> Report {
        lint(&Corpus::in_memory(files.iter().copied()))
    }

    const BOTH: &str =
        "fn both(d: &D) {\n    for f in d.flows() {}\n    for g in d.datagram_flows() {}\n}\n";

    #[test]
    fn datagram_half_lint_passes_a_walk_of_both_halves_and_a_delegation() {
        let delegate = "pub fn rows(d: &D) -> Vec<R> {\n    let mut v = d.flows().collect();\n    push_datagram_rows(&mut v);\n    v\n}\n";
        let report = lint_of(&[
            ("crates/wz-analyze/src/a.rs", BOTH),
            ("crates/wz-analyze/src/b.rs", delegate),
        ]);
        assert_eq!(report.code, 0);
        assert_eq!(
            report.stdout,
            "datagram-half lint: OK (every flows() walk under crates/wz-analyze names the other half; 2 file(s))\n"
        );
    }

    #[test]
    fn datagram_half_lint_fails_a_walk_of_the_stream_half_alone() {
        let one = "fn stream_only(d: &D) {\n    // datagram_flows() in a comment is no walk\n    let s = \"datagram\";\n    for f in d.flows() {}\n}\n";
        let report = lint_of(&[
            ("crates/wz-analyze/src/a.rs", BOTH),
            ("crates/wz-analyze/src/b.rs", one),
        ]);
        assert_eq!(report.code, 1);
        assert!(report.stderr.starts_with(
            "datagram-half lint: FAIL\n  b.rs::stream_only walks flows() and never names the other half\n\n`Dissection::flows()` is the TCP half."
        ));
        assert!(report
            .stderr
            .ends_with("`DATAGRAM-HALF-NOT-APPLICABLE` in its body beside the reason.\n"));
    }

    #[test]
    fn datagram_half_lint_reads_the_exemption_from_the_raw_text() {
        let exempt = "fn tcp(d: &D) {\n    // DATAGRAM-HALF-NOT-APPLICABLE: the TCP reassembly view\n    for f in d.flows() {}\n}\n";
        let report = lint_of(&[
            ("crates/wz-analyze/src/a.rs", BOTH),
            ("crates/wz-analyze/src/b.rs", exempt),
        ]);
        assert_eq!(report.code, 0);
        assert!(report
            .stdout
            .contains("names the other half, 1 exempted; 2 file(s))"));
    }

    #[test]
    fn datagram_half_lint_refuses_a_population_too_thin_to_judge() {
        let report = lint_of(&[
            ("crates/wz-analyze/src/a.rs", BOTH),
            ("crates/wz-analyze/target/b.rs", BOTH),
            ("crates/other/src/c.rs", BOTH),
        ]);
        assert_eq!(report.code, 1);
        assert_eq!(
            report.stderr,
            "datagram-half lint: FAIL — scanned 1 file(s) under crates/wz-analyze, fewer than the 2 that tree has. A checker that found nothing to read must not report OK.\n"
        );
    }

    #[test]
    fn datagram_half_lint_orders_files_by_path_components() {
        let one = "fn x(d: &D) {\n    d.flows();\n}\n";
        let found = walks(&Corpus::in_memory([
            ("crates/wz-analyze/src-b/z.rs", one),
            ("crates/wz-analyze/src/y.rs", one),
        ]));
        let order: Vec<&str> = found.offenders.iter().map(|(f, _)| f.as_str()).collect();
        assert_eq!(order, ["y.rs", "z.rs"]);
    }
}
