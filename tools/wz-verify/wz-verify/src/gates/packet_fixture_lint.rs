// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `packet-fixture-lint`: every crate that lays packets by hand names a test that reads the
//! checksum counters back, and no fixture writes into a checksummed frame without refilling it.
//!
//! The port of `scripts/lib/packet_fixture_lint.py`, whose docstring states the two failures
//! it ends and what it deliberately does not check. Its output is that script's, byte for byte,
//! on a tree where the two readers agree.
//!
//! Deliberate differences:
//!
//! 1. The sources are the corpus's `.rs` files under `crates/` (tracked, and untracked but not
//!    ignored), less a `target` or `vendor` tree's, and the manifests are its
//!    `crates/*/Cargo.toml`. The script walks the disk, so it also reads an ignored file. A file
//!    with no `copy_from_slice` holds no indexed write and is not scanned further; the script
//!    scans it and finds nothing.
//! 2. A file that is not UTF-8 is read with its invalid bytes replaced; the script reads it in
//!    the locale's encoding, and a corpus that cannot be read ends with
//!    `packet-fixture-lint: FAIL` and `  - cannot read the tree: <why>` on stderr, exit 1, where the script ends with
//!    a traceback.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use wz_corpus::pyre::{self, Caps, Re};
use wz_corpus::{py, Corpus};

use crate::gate::{Context, Gate, Report};

const FIXTURE_CRATE: &str = "wz-packet-fixtures";

/// crate -> (the file holding its witness, the test's name).
const WITNESSES: &[(&str, &str, &str)] = &[
    (
        "wz-analyze",
        "crates/wz-analyze/tests/binary.rs",
        "the_fixtures_this_file_builds_are_checksum_clean",
    ),
    (
        "wz-capi-dissect",
        "crates/wz-capi-dissect/src/lib.rs",
        "the_fixtures_this_file_builds_are_checksum_clean",
    ),
    (
        "wz-capture",
        "crates/wz-capture/src/lib.rs",
        "the_builders_in_this_module_are_checksum_clean",
    ),
    (
        "wz-integration-tests",
        "crates/wz-integration-tests/src/lib.rs",
        "the_synthesised_pcap_is_checksum_clean",
    ),
    (
        "wz-replay",
        "crates/wz-replay/tests/binary.rs",
        "every_fixture_capture_is_checksum_clean",
    ),
    (
        "wz-tls-record",
        "crates/wz-tls-record/tests/end_to_end.rs",
        "the_fixtures_this_file_builds_are_checksum_clean",
    ),
];

/// The counters a witness has to reach.
const COUNTERS: [&str; 2] = ["checksum_invalid", "checksum_valid"];

static BOUND_FROM_CALL: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"let mut (\w+)\s*=\s*([\w:]*[a-z_0-9]+)\s*\(", pyre::M));
/// The script's `\bfill_\w*checksum\s*\(`, its `\b` read by [`at_word_start`].
static FILLS_CHECKSUM: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"fill_\w*checksum\s*\(", pyre::NONE));
/// The script's `\bfn\s+...`, its `\b` read by [`at_word_start`].
static CHECKSUMMED_BUILDER: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"fn\s+([a-z_0-9]+)\s*\([^)]*\)[^{]*\{", pyre::M));
static INDEXED_WRITE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"(\w+)\[(\d+)\.\.(\d+)\]\s*\.copy_from_slice", pyre::NONE));
const ETHERNET_HEADER: u64 = 14;
static REFILL: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"(?:set_tcp_source_port|fill_\w*checksum)\s*\(", pyre::NONE));
/// The script's `\bassert_ne!\s*\(`, its `\b` read by [`at_word_start`].
static DELIBERATE: LazyLock<Re> = LazyLock::new(|| Re::new(r"assert_ne!\s*\(", pyre::NONE));
static NEXT_FN: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\n\s*(?:pub )?(?:async )?fn ", pyre::NONE));

const WRITE_WINDOW: usize = 40;
const REFILL_WINDOW: usize = 15;
const IPV4_HEADER_END: u64 = ETHERNET_HEADER + 20;

/// Python's `\b` before `pattern`, a pattern whose first character is a word character: the
/// leftmost match in `text` at or after `from` that no word character precedes, with the offset
/// its spans are relative to.
///
/// Written out rather than left to `\b` because `pyre` translates `\b` into lookarounds,
/// which send `fancy_regex` to its backtracking engine; over a source of a megabyte that engine
/// stops at its backtrack limit and the search reads as no match, so a witness or a builder the
/// script finds goes missing. Without the lookarounds the pattern runs on the linear engine.
fn at_word_start<'t>(pattern: &Re, text: &'t str, from: usize) -> Option<(usize, Caps<'t>)> {
    let mut at = from;
    while at <= text.len() {
        let m = pattern.search(&text[at..])?;
        let start = at + m.start();
        let word_before = text[..start]
            .chars()
            .next_back()
            .is_some_and(|c| c == '_' || pyre::unicode_alnum(c));
        if !word_before {
            return Some((at, m));
        }
        at = start + text[start..].chars().next().map_or(1, char::len_utf8);
    }
    None
}

fn witness(crate_name: &str) -> Option<(&'static str, &'static str)> {
    WITNESSES
        .iter()
        .find(|(c, _, _)| *c == crate_name)
        .map(|(_, rel, test)| (*rel, *test))
}

/// Every workspace member whose manifest names the fixture crate.
fn crates_depending_on_fixtures(corpus: &Corpus) -> Result<BTreeSet<String>, String> {
    let mut out = BTreeSet::new();
    for (path, entry) in corpus.entries() {
        let Some(name) = path
            .strip_prefix("crates/")
            .and_then(|rest| rest.strip_suffix("/Cargo.toml"))
        else {
            continue;
        };
        if !entry.is_blob() || name.contains('/') || name == FIXTURE_CRATE {
            continue;
        }
        let text = corpus.text(path).map_err(|e| e.to_string())?.unwrap_or("");
        if text.contains(FIXTURE_CRATE) {
            out.insert(name.to_string());
        }
    }
    Ok(out)
}

fn witness_findings(corpus: &Corpus) -> Result<Vec<String>, String> {
    let found = crates_depending_on_fixtures(corpus)?;
    if found.is_empty() {
        return Ok(vec![format!(
            "no workspace member depends on `{FIXTURE_CRATE}`. An empty population is \
             indistinguishable from total compliance, so this cannot pass -- the dependency has \
             probably been renamed"
        )]);
    }
    let mut findings = Vec::new();
    for name in found.iter().filter(|c| witness(c).is_none()) {
        findings.push(format!(
            "`{name}` lays packets by hand (it depends on {FIXTURE_CRATE}) and this table names \
             no witness for it. Add a test that reads a checksum counter back off a capture its \
             own fixtures built -- a builder is correct until somebody edits it, and the edit \
             costs nothing in a file that never looks"
        ));
    }
    for (name, _, _) in WITNESSES.iter().filter(|(c, _, _)| !found.contains(*c)) {
        findings.push(format!(
            "the table names `{name}` and its manifest no longer depends on {FIXTURE_CRATE} -- \
             the row is stale"
        ));
    }
    for (name, rel, test) in WITNESSES.iter().filter(|(c, _, _)| found.contains(*c)) {
        let Some(src) = corpus.text(rel).map_err(|e| e.to_string())? else {
            findings.push(format!("`{name}`'s row names {rel}, which is not there"));
            continue;
        };
        let head = Re::new(&format!(r"fn {}\s*\(", pyre::escape(test)), pyre::NONE);
        let Some((at, m)) = at_word_start(&head, src, 0) else {
            findings.push(format!(
                "`{name}`'s row names test `{test}`, which is not in {rel} -- a renamed test \
                 holds nothing"
            ));
            continue;
        };
        let rest = &src[at + m.end()..];
        let body = match NEXT_FN.search(rest) {
            Some(next) => &rest[..next.start()],
            None => rest,
        };
        if !COUNTERS.iter().any(|c| body.contains(c)) {
            findings.push(format!(
                "`{name}`'s witness `{test}` does not read any of ['{}', '{}']. It may assert \
                 something true; it is not asserting that this crate's fixtures are \
                 checksum-clean",
                COUNTERS[0], COUNTERS[1]
            ));
        }
    }
    Ok(findings)
}

/// The repair that fits a write at byte `lo`.
fn repair_for(lo: u64) -> &'static str {
    if lo < IPV4_HEADER_END {
        return "That is inside the IPv4 HEADER: refill with \
                `wz_packet_fixtures::fill_ipv4_checksum`, and if the bytes are the source or \
                destination ADDRESS refill the transport sum too -- the pseudo-header takes them, \
                so an address edit breaks both axes while a TTL edit breaks only the IPv4 one";
    }
    "That is inside the TRANSPORT segment: refill with \
     `wz_packet_fixtures::fill_tcp_checksum` or `fill_udp_checksum`. `set_tcp_source_port` \
     does the edit and the refill together, but ONLY for the TCP source port -- it is the one \
     field with a helper, so any other edit refills explicitly. A raw write leaves the frame \
     corrupt on the transport axis alone, and the IPv4 axis staying clean is why nobody notices"
}

/// Every function in `src` whose body (to the next function's head) fills a checksum.
fn checksummed_builders(src: &str) -> BTreeSet<String> {
    let mut starts: Vec<(String, usize)> = Vec::new();
    let mut from = 0;
    while let Some((at, m)) = at_word_start(&CHECKSUMMED_BUILDER, src, from) {
        from = at + m.end();
        starts.push((m.g(1).to_string(), from));
    }
    let mut out = BTreeSet::new();
    for (idx, (name, at)) in starts.iter().enumerate() {
        let end = starts.get(idx + 1).map_or(src.len(), |(_, next)| *next);
        if at_word_start(&FILLS_CHECKSUM, &src[*at..end], 0).is_some() {
            out.insert(name.clone());
        }
    }
    out
}

/// Python's `int()` of a run of digits: its value (saturated) and how it prints.
fn digits(text: &str) -> (u64, String) {
    let shown = text.trim_start_matches('0');
    let shown = if shown.is_empty() { "0" } else { shown };
    (shown.parse().unwrap_or(u64::MAX), shown.to_string())
}

/// Findings, and how many candidate writes were examined.
fn edit_findings(files: &[(String, &str)]) -> (Vec<String>, usize) {
    let mut findings = Vec::new();
    let mut examined = 0;
    for (rel, text) in files {
        // Every candidate is an indexed `.copy_from_slice` write.
        if !text.contains("copy_from_slice") {
            continue;
        }
        let lines = py::splitlines(text);
        let builders = checksummed_builders(text);
        let mut bound: BTreeMap<String, usize> = BTreeMap::new();
        for (i, line) in lines.iter().enumerate() {
            if let Some(m) = BOUND_FROM_CALL.search(line) {
                let callee = m.g(2).rsplit("::").next().unwrap_or("");
                if builders.contains(callee) {
                    bound.insert(m.g(1).to_string(), i);
                }
            }
            let Some(w) = INDEXED_WRITE.search(line) else {
                continue;
            };
            let name = w.g(1);
            let (lo, lo_shown) = digits(w.g(2));
            let Some(&at) = bound.get(name) else {
                continue;
            };
            if i - at > WRITE_WINDOW || lo < ETHERNET_HEADER {
                continue;
            }
            examined += 1;
            let end = (i + REFILL_WINDOW + 1).min(lines.len());
            let window = lines[i..end].join("\n");
            if REFILL.is_match(&window) && window.contains(name) {
                continue;
            }
            if at_word_start(&DELIBERATE, &window, 0).is_some() && window.contains(name) {
                continue;
            }
            findings.push(format!(
                "{rel}:{}: `{name}` was built by a packet builder on line {} and is written at \
                 byte {lo_shown}, which is inside what its checksums cover, with no refill after \
                 it. {}",
                i + 1,
                at + 1,
                repair_for(lo)
            ));
        }
    }
    (findings, examined)
}

/// The `.rs` files under `crates/`, less a `target` or `vendor` tree's, in the script's
/// order (part by part).
fn rust_files(corpus: &Corpus) -> Result<Vec<(String, &str)>, String> {
    let mut out = Vec::new();
    for file in corpus.rust_sources("crates") {
        let below = &file.path()["crates/".len()..];
        if below.split('/').any(|p| p == "target" || p == "vendor") {
            continue;
        }
        out.push((
            file.path().to_string(),
            file.text().map_err(|e| e.to_string())?,
        ));
    }
    out.sort_by(|(a, _), (b, _)| a.split('/').cmp(b.split('/')));
    Ok(out)
}

fn check(corpus: &Corpus) -> Result<Report, String> {
    let (edits, examined) = edit_findings(&rust_files(corpus)?);
    let mut findings = witness_findings(corpus)?;
    findings.extend(edits);
    let mut report = Report::default();
    if !findings.is_empty() {
        report.code = 1;
        report.err("packet-fixture-lint: FAIL");
        for f in findings {
            report.err(format!("  - {f}"));
        }
        report.err("\n  Edit packet_fixture_lint.py in the same commit as the change.");
        return Ok(report);
    }
    report.out(format!(
        "  packet-fixture-lint: {} crate(s) lay packets by hand, each with a witness that reads a \
         checksum counter; {examined} post-build edit(s) into a checksummed frame, 0 left \
         unrepaired",
        WITNESSES.len()
    ));
    Ok(report)
}

const CHECKSUMMED: &str = "fn built(p: &[u8]) -> Vec<u8> {\n    let mut f = vec![0u8; 60];\n    \
                           fill_tcp_checksum([0;4], [0;4], &mut f);\n    f\n}\n";
const RAW: &str = "fn frame(p: &[u8]) -> Vec<u8> {\n    vec![0u8; 60]\n}\n";

/// A detector case: its name, the source, the findings and the candidates it wants.
type Case = (&'static str, String, usize, usize);

fn cases() -> Vec<Case> {
    let t = |builder: &str, body: &str| format!("{builder}fn t() {{\n{body}}}\n");
    vec![
        (
            "a raw write into a checksummed frame is CAUGHT",
            t(
                CHECKSUMMED,
                "    let mut f = built(b\"x\");\n    f[34..36].copy_from_slice(&1u16.to_be_bytes());\n",
            ),
            1,
            1,
        ),
        (
            "and the same write with a refill after it is clean",
            t(
                CHECKSUMMED,
                "    let mut f = built(b\"x\");\n    f[34..36].copy_from_slice(&1u16.to_be_bytes());\n    \
                 fill_tcp_checksum([0;4], [0;4], &mut f);\n",
            ),
            0,
            1,
        ),
        (
            "A RAW ETHERNET FRAME IS NOT CLAIMED -- its builder fills no checksum, so there is \
             nothing over those bytes to corrupt. This is the case a name-based population would \
             have reported as a defect that cannot exist",
            t(
                RAW,
                "    let mut f = frame(b\"x\");\n    f[14..16].copy_from_slice(&300u16.to_be_bytes());\n",
            ),
            0,
            0,
        ),
        (
            "A NEGATIVE CONTROL is not a defect: a fixture that corrupts a frame and ASSERTS the \
             sum broke is proving the class is real, and demanding a refill there would delete \
             the proof",
            t(
                CHECKSUMMED,
                "    let mut f = built(b\"x\");\n    f[34..36].copy_from_slice(&1u16.to_be_bytes());\n    \
                 assert_ne!(tcp_sum_of(&f), 0, \"must break\");\n",
            ),
            0,
            1,
        ),
        (
            "a write INSIDE the Ethernet header is not covered either",
            t(
                CHECKSUMMED,
                "    let mut f = built(b\"x\");\n    f[0..6].copy_from_slice(&[1, 2, 3, 4, 5, 6]);\n",
            ),
            0,
            0,
        ),
    ]
}

fn one(src: &str) -> (Vec<String>, usize) {
    edit_findings(&[("fx.rs".to_string(), src)])
}

fn ipv4_write() -> String {
    format!(
        "{CHECKSUMMED}fn t() {{\n    let mut f = built(b\"x\");\n    f[26..30].copy_from_slice(&[1, 2, 3, 4]);\n}}\n"
    )
}

fn segment_write() -> String {
    format!(
        "{CHECKSUMMED}fn t() {{\n    let mut f = built(b\"x\");\n    \
         f[36..38].copy_from_slice(&1u16.to_be_bytes());\n}}\n"
    )
}

/// The advice checks: the first failure's text, if any.
fn advice_failure() -> Option<String> {
    for (label, src, want) in [
        ("an IPv4-header write", ipv4_write(), "fill_ipv4_checksum"),
        ("a segment write", segment_write(), "fill_tcp_checksum"),
    ] {
        let (got, _) = one(&src);
        if got.len() != 1 || !got[0].contains(want) {
            return Some(format!(
                "  packet-fixture SELFTEST FAIL: {label} must be told to use `{want}`\n    got {}",
                crate::text::py_str_list(&got)
            ));
        }
    }
    let segment = one(&segment_write()).0;
    if one(&ipv4_write()).0 == segment {
        return Some("  packet-fixture SELFTEST FAIL: both layers get one sentence".to_string());
    }
    if !segment[0].contains("ONLY for the TCP source port") {
        return Some(format!(
            "  packet-fixture SELFTEST FAIL: the advice offers `set_tcp_source_port` without \
             saying it edits ONE field\n    got {}",
            segment[0]
        ));
    }
    None
}

/// The failure of one detector case, if it fails.
fn case_failure((name, src, want_findings, want_examined): &Case) -> Option<String> {
    let (got, examined) = one(src);
    (got.len() != *want_findings || examined != *want_examined).then(|| {
        format!(
            "  packet-fixture SELFTEST FAIL: {name}\n    want {want_findings} finding(s) over \
             {want_examined} candidate(s)\n    got  {} over {examined}",
            got.len()
        )
    })
}

fn selftest() -> Report {
    let mut report = Report::default();
    if let Some(failure) = advice_failure() {
        report.code = 1;
        report.out(failure);
        return report;
    }
    let cases = cases();
    for failure in cases.iter().filter_map(case_failure) {
        report.code = 1;
        report.out(failure);
    }
    if report.code == 0 {
        report.out(format!(
            "  packet-fixture selftest: {} detector case(s) hold",
            cases.len()
        ));
    }
    report
}

/// The gate.
pub struct PacketFixtureLint;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &PacketFixtureLint;

impl Gate for PacketFixtureLint {
    fn python(&self) -> &'static str {
        "scripts/lib/packet_fixture_lint.py"
    }

    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    fn check(&self, cx: &Context) -> Report {
        match cx.corpus().map_err(|e| e.to_string()).and_then(check) {
            Ok(report) => report,
            Err(e) => {
                let mut report = Report::refused("packet-fixture-lint: FAIL");
                report.err(format!("  - cannot read the tree: {e}"));
                report
            }
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    /// The script's own `main`: `--selftest` anywhere in argv, else the check.
    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        if argv.iter().any(|a| a == "--selftest") {
            self.selftest(cx)
        } else {
            self.check(cx)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn holds(prefix: &str) {
        let case = cases()
            .into_iter()
            .find(|c| c.0.starts_with(prefix))
            .unwrap();
        assert_eq!(case_failure(&case), None);
    }

    #[test]
    fn packet_fixture_catches_a_raw_write_into_a_checksummed_frame() {
        holds("a raw write into a checksummed frame");
    }

    #[test]
    fn packet_fixture_passes_the_write_refilled_after_it() {
        holds("and the same write with a refill");
    }

    #[test]
    fn packet_fixture_does_not_claim_a_raw_ethernet_frame() {
        holds("A RAW ETHERNET FRAME");
    }

    #[test]
    fn packet_fixture_passes_a_negative_control() {
        holds("A NEGATIVE CONTROL");
    }

    #[test]
    fn packet_fixture_ignores_a_write_inside_the_ethernet_header() {
        holds("a write INSIDE the Ethernet header");
    }

    #[test]
    fn packet_fixture_fits_the_advice_to_the_layer() {
        assert_eq!(advice_failure(), None);
        let (got, _) = one(&segment_write());
        assert!(got[0].starts_with(
            "fx.rs:8: `f` was built by a packet builder on line 7 and is written at byte 36, "
        ));
    }

    #[test]
    fn packet_fixture_selftest_holds() {
        let report = selftest();
        assert_eq!(report.code, 0, "{}", report.stdout);
        assert_eq!(
            report.stdout,
            "  packet-fixture selftest: 5 detector case(s) hold\n"
        );
    }

    /// About a megabyte and a half of functions, the size of the largest sources the gate reads.
    fn filler() -> String {
        (0..40_000)
            .map(|i| format!("fn filler_{i}(x: u8) -> u8 {{ x }}\n"))
            .collect()
    }

    #[test]
    fn packet_fixture_finds_a_witness_past_a_megabyte() {
        let mut files: Vec<(String, String)> = Vec::new();
        for (name, rel, test) in WITNESSES {
            files.push((
                format!("crates/{name}/Cargo.toml"),
                format!("[dependencies]\n{FIXTURE_CRATE} = {{ path = \"..\" }}\n"),
            ));
            files.push((
                rel.to_string(),
                format!(
                    "{}fn {test}() {{ assert_eq!(s.checksum_valid, 3); }}\n",
                    filler()
                ),
            ));
        }
        assert_eq!(
            witness_findings(&Corpus::in_memory(files)).unwrap(),
            Vec::<String>::new()
        );
    }

    #[test]
    fn packet_fixture_weighs_a_builder_past_a_megabyte() {
        let src = format!(
            "{}{CHECKSUMMED}fn t() {{\n    let mut f = built(b\"x\");\n    \
             f[34..36].copy_from_slice(&1u16.to_be_bytes());\n}}\n",
            filler()
        );
        let (got, examined) = edit_findings(&[("big.rs".to_string(), src.as_str())]);
        assert_eq!((got.len(), examined), (1, 1));
    }

    #[test]
    fn packet_fixture_reads_a_word_boundary_as_python_does() {
        assert!(at_word_start(&FILLS_CHECKSUM, "refill_tcp_checksum(", 0).is_none());
        assert!(at_word_start(&FILLS_CHECKSUM, "\u{e9}fill_tcp_checksum(", 0).is_none());
        assert!(at_word_start(&FILLS_CHECKSUM, "x.fill_tcp_checksum (", 0).is_some());
        let text = "refill_a_checksum(); fill_b_checksum(";
        let (at, m) = at_word_start(&FILLS_CHECKSUM, text, 0).unwrap();
        assert_eq!((at + m.start(), m.g(0)), (21, "fill_b_checksum("));
        assert_eq!(
            checksummed_builders("fn a() { fill_x_checksum(); }\nfn b() {}\nxfn c() {}\n"),
            BTreeSet::from(["a".to_string()])
        );
    }

    #[test]
    fn packet_fixture_names_each_witness_defect() {
        let manifest = |name: &str, dep: bool| {
            (
                format!("crates/{name}/Cargo.toml"),
                if dep {
                    format!("[dependencies]\n{FIXTURE_CRATE} = {{ path = \"..\" }}\n")
                } else {
                    String::new()
                },
            )
        };
        let mut files = vec![
            manifest("wz-new", true),
            manifest("wz-capture", false),
            manifest(FIXTURE_CRATE, true),
        ];
        for (name, rel, test) in WITNESSES {
            if *name == "wz-capture" {
                continue;
            }
            files.push(manifest(name, true));
            let body = match *name {
                "wz-analyze" => String::new(),
                "wz-replay" => {
                    format!("fn {test}() {{ assert_eq!(1, 1); }}\nfn next() {{ checksum_valid }}\n")
                }
                _ => format!("fn {test}() {{ let c = s.checksum_invalid; }}\n"),
            };
            if !body.is_empty() {
                files.push((rel.to_string(), body));
            }
        }
        let corpus = Corpus::in_memory(files);
        assert_eq!(
            witness_findings(&corpus).unwrap(),
            vec![
                "`wz-new` lays packets by hand (it depends on wz-packet-fixtures) and this table \
                 names no witness for it. Add a test that reads a checksum counter back off a \
                 capture its own fixtures built -- a builder is correct until somebody edits it, \
                 and the edit costs nothing in a file that never looks"
                    .to_string(),
                "the table names `wz-capture` and its manifest no longer depends on \
                 wz-packet-fixtures -- the row is stale"
                    .to_string(),
                "`wz-analyze`'s row names crates/wz-analyze/tests/binary.rs, which is not there"
                    .to_string(),
                "`wz-replay`'s witness `every_fixture_capture_is_checksum_clean` does not read \
                 any of ['checksum_invalid', 'checksum_valid']. It may assert something true; it \
                 is not asserting that this crate's fixtures are checksum-clean"
                    .to_string(),
            ]
        );
    }
}
