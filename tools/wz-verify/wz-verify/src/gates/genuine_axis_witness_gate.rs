// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `genuine-axis`: how many handshake-negotiated axes are witnessed by a test that drives a
//! foreign implementation, as a ratcheted number.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! genuine_axis_witness_gate`. It is the port of the script of the same name, whose output it gave
//! byte for byte; that script is deleted, and the rule is this file's. Neither derivation is
//! written here: the axes are [`super::negotiated_axis_witness_gate`]'s ([`axes_of`]), the foreign
//! corpus [`super::crossimpl_corpus`]'s, and this file is the join and the floor.
//!
//! # The rule
//!
//! How many handshake-negotiated axes are witnessed by a test that drives a foreign implementation
//! is a ratcheted number. Neither derivation is this gate's: the axes are
//! `negotiated_axis_witness_gate`'s and the tests that can witness a foreign implementation are
//! `crossimpl_corpus`'s; an axis counts when one of its witnesses is such a test. The count must
//! equal `GENUINE_AXIS_FLOOR`: below it an axis lost its foreign witness, above it the floor is
//! raised in the same commit.
//!
//! # Differences from the script
//!
//! 1. The sources are the corpus's `.rs` files (tracked, and untracked but not ignored), where
//!    the script walks the disk; a driven binary's `src` directory is one that holds a file of
//!    the corpus.
//! 2. `WZ_REPO_ROOT` is not read: the tree is the one the gate is handed (`--root`).
//! 3. A missing `session_actions.rs` or `peer_init_caps.rs`, or a corpus the crossimpl scan
//!    cannot resolve, ends with one line on stderr, exit 1, where the script dies with a
//!    traceback (exit 1). A file that is not UTF-8 is read with its invalid bytes replaced.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

use crate::gate::{Context, Gate, Origin, Reads, Report};

use super::crossimpl_corpus;
use super::negotiated_axis_witness_gate::{
    assert_arguments, axes_of, rust_sources_in, text_of, witnesses, Axis, ACTIONS_REL, CAPS_REL,
};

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

/// Measured, not chosen: the number this gate prints. Raise it in the commit that adds the next
/// witness; the gate reds in both directions.
///
/// 8 -> 7: `body:batch_size` went. Its foreign witnesses were the fragmentation legs against
/// zenohd (`wz_fragment_rx_zenohd_interop.rs`, `wz_fragment_tx_zenohd_interop.rs`,
/// `wz_channel_reassembly_zenohd_interop.rs`), which read the negotiated batch off
/// `negotiated_batch_mtu()`; their coop-client forms state the batch in the
/// client's configuration and judge the split on the wire, and read no negotiated value. Restoring
/// it is a leg that reads the batch a genuine zenohd answered below the one wz offered.
pub const GENUINE_AXIS_FLOOR: usize = 7;

/// The log macros a driven binary reports through.
static LOG_OPEN_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\blog::(?:error|warn|info|debug|trace)!\s*\(", pyre::NONE));
/// String literals inside one macro argument list, escapes honoured.
static STR_LIT_RE: LazyLock<Re> = LazyLock::new(|| Re::new(r#""((?:[^"\\]|\\.)*)""#, pyre::NONE));
static THREE_LETTERS: LazyLock<Re> = LazyLock::new(|| Re::new(r"[A-Za-z]{3}", pyre::NONE));

/// How much of a demo's line an assertion must reproduce before the two are joined.
pub const MIN_SHARED_LITERAL: usize = 20;

/// A path below `crates/`, as the script spells the corpus: the root's `crates/` dropped.
fn below_crates(path: &str) -> String {
    path.strip_prefix("crates/").unwrap_or(path).to_string()
}

/// `corpus_files` and `driven_binaries` in one scan: each foreign-corpus file, by its path below
/// `crates/`, and the wz binaries it drives.
fn foreign_corpus(corpus: &Corpus) -> Result<BTreeMap<String, Vec<String>>, String> {
    let mut out = BTreeMap::new();
    for cf in crossimpl_corpus::scan_all(corpus)? {
        if cf.classes.is_empty() {
            continue;
        }
        out.insert(
            below_crates(&cf.path),
            cf.binaries.iter().map(|b| b.to_string()).collect(),
        );
    }
    Ok(out)
}

/// `macro_invocations`: every macro the opener finds, its argument list by bracket matching,
/// strings and escapes honoured.
pub fn macro_invocations<'t>(text: &'t str, opener: &Re) -> Vec<&'t str> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    for m in opener.finditer(text) {
        let open_at = m.end() - 1;
        let mut depth = 0i64;
        let mut in_str = false;
        let mut esc = false;
        for (k, &ch) in bytes.iter().enumerate().skip(open_at) {
            if esc {
                esc = false;
                continue;
            }
            if ch == b'\\' {
                esc = true;
                continue;
            }
            if ch == b'"' {
                in_str = !in_str;
                continue;
            }
            if in_str {
                continue;
            }
            if ch == b'(' {
                depth += 1;
            } else if ch == b')' {
                depth -= 1;
                if depth == 0 {
                    out.push(&text[open_at + 1..k]);
                    break;
                }
            }
        }
    }
    out
}

fn call_of(accessor: &str) -> Re {
    Re::new(
        &format!(r"\.\s*{}\s*\(", pyre::escape(accessor)),
        pyre::NONE,
    )
}

/// `reported_prefixes`: the literal prefix of every log line a binary emits from `accessor`, up
/// to the first `{`.
pub fn reported_prefixes(accessor: &str, binary_sources: &[&str]) -> Vec<String> {
    let call = call_of(accessor);
    let mut out: Vec<String> = Vec::new();
    for text in binary_sources {
        if !call.is_match(text) {
            continue;
        }
        for args in macro_invocations(text, &LOG_OPEN_RE) {
            if !call.is_match(args) {
                continue;
            }
            let Some(lit) = STR_LIT_RE.search(args) else {
                continue;
            };
            let prefix = lit.g(1).split('{').next().unwrap_or_default();
            if !prefix.is_empty() && !out.iter().any(|p| p == prefix) {
                out.push(prefix.to_string());
            }
        }
    }
    out
}

/// `shared_head`: how much of `literal`'s head is a tail of `prefix`, in characters, when that
/// run holds a word (three letters); 0 else.
pub fn shared_head(prefix: &str, literal: &str) -> usize {
    let lit: Vec<(usize, char)> = literal.char_indices().collect();
    let most = prefix.chars().count().min(lit.len());
    for k in (1..=most).rev() {
        let head = match lit.get(k) {
            Some((at, _)) => &literal[..*at],
            None => literal,
        };
        if prefix.ends_with(head) {
            return if THREE_LETTERS.is_match(head) { k } else { 0 };
        }
    }
    0
}

/// The sources of the binary a corpus file drives.
pub type CrateSources<'a> = &'a dyn Fn(&str) -> Vec<&'a str>;

/// `reported_witnesses`: the corpus files that witness `accessor` across a process boundary,
/// and the reports too short to join, each a complaint.
pub fn reported_witnesses(
    accessor: &str,
    sources: &[(String, &str)],
    corpus: &BTreeSet<String>,
    binaries: &BTreeMap<String, Vec<String>>,
    crate_sources: CrateSources,
) -> (Vec<String>, Vec<String>) {
    let mut hits: Vec<String> = Vec::new();
    let mut unjoinable = Vec::new();
    for path in corpus {
        // `dict(sources)`: a later entry of a path is the one read.
        let Some((_, text)) = sources.iter().rev().find(|(p, _)| p == path) else {
            continue;
        };
        for binary in binaries.get(path).into_iter().flatten() {
            for prefix in reported_prefixes(accessor, &crate_sources(binary)) {
                let mut best = 0;
                for arg in assert_arguments(text) {
                    for lit in STR_LIT_RE.finditer(arg) {
                        best = best.max(shared_head(&prefix, lit.g(1)));
                    }
                }
                if best >= MIN_SHARED_LITERAL {
                    if !hits.contains(path) {
                        hits.push(path.clone());
                    }
                } else if best > 0 {
                    unjoinable.push(format!(
                        "genuine-axis: {path} asserts on {best} character(s) of {binary}'s {} \
                         report {}, below the {MIN_SHARED_LITERAL} this join requires -- a report \
                         a test cannot be shown to be reading is not a witness",
                        py::py_repr_str(accessor),
                        py::py_repr_str(&prefix)
                    ));
                }
            }
        }
    }
    hits.sort();
    (hits, unjoinable)
}

/// `join`: the foreign-corpus files that witness each axis.
pub fn join(
    axes: &[Axis],
    sources: &[(String, &str)],
    corpus: &BTreeSet<String>,
) -> BTreeMap<String, Vec<String>> {
    let mut out = BTreeMap::new();
    for (axis, _slot, accessors) in axes {
        let mut hits: Vec<String> = Vec::new();
        for (accessor, also) in accessors {
            for path in witnesses(accessor, sources, also.as_deref()) {
                if corpus.contains(&path) && !hits.contains(&path) {
                    hits.push(path);
                }
            }
        }
        hits.sort();
        out.insert(axis.clone(), hits);
    }
    out
}

/// `decide`: the ratchet, both directions red.
pub fn decide(genuine: usize, floor: usize) -> (u8, Option<String>) {
    if genuine < floor {
        return (
            1,
            Some(format!(
                "genuine-axis: {genuine} axis(es) have a foreign witness and the floor is {floor} \
                 -- an axis LOST its genuine witness. Restore it, or lower the floor in the same \
                 commit and say which axis went"
            )),
        );
    }
    if genuine > floor {
        return (
            1,
            Some(format!(
                "genuine-axis: {genuine} axis(es) have a foreign witness and the floor is {floor} \
                 -- raise GENUINE_AXIS_FLOOR to {genuine} in this commit. A high-water mark nobody \
                 moves stops being a ratchet"
            )),
        );
    }
    (0, None)
}

fn run(corpus: &Corpus, floor: usize) -> Result<Report, String> {
    let actions = text_of(corpus, ACTIONS_REL)?;
    let caps = text_of(corpus, CAPS_REL)?;
    let (axes, unresolved) = axes_of(actions, caps);
    let mut failures = Vec::new();
    if axes.is_empty() {
        failures.push(
            "genuine-axis: the axis population is EMPTY -- the join would report over nothing"
                .to_string(),
        );
    }
    for method in &unresolved {
        failures.push(format!(
            "genuine-axis: {method} writes a slot the axis derivation cannot resolve -- \
             UNCLASSIFIED is red, not a pass"
        ));
    }
    let driven = foreign_corpus(corpus)?;
    let corpus_set: BTreeSet<String> = driven.keys().cloned().collect();
    if corpus_set.is_empty() {
        failures.push(
            "genuine-axis: the FOREIGN CORPUS is empty -- every axis would read synthetic-only \
             and this gate would be measuring its own inability to resolve the corpus"
                .to_string(),
        );
    }
    let sources = rust_sources_in(corpus, "crates")?;
    let witnessed = join(&axes, &sources, &corpus_set);

    let crate_dirs: BTreeSet<&String> = driven.values().flatten().collect();
    let mut crate_text: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for binary in crate_dirs {
        let src = format!("crates/{binary}/src");
        let prefix = format!("{src}/");
        if !corpus.files().iter().any(|f| f.path().starts_with(&prefix)) {
            failures.push(format!(
                "genuine-axis: the corpus drives {} and there is no {src} to read its reports \
                 from -- UNCLASSIFIED is red, not a pass",
                py::py_repr_str(binary)
            ));
            crate_text.insert(binary.clone(), Vec::new());
            continue;
        }
        let texts = rust_sources_in(corpus, &src)?
            .into_iter()
            .map(|(_, t)| t)
            .collect();
        crate_text.insert(binary.clone(), texts);
    }
    let crate_sources = |b: &str| crate_text.get(b).cloned().unwrap_or_default();

    let mut reported: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for (axis, _slot, accessors) in &axes {
        let mut hits: Vec<String> = Vec::new();
        for (accessor, _also) in accessors {
            let (found, unjoinable) =
                reported_witnesses(accessor, &sources, &corpus_set, &driven, &crate_sources);
            failures.extend(unjoinable);
            for path in found {
                if !hits.contains(&path) {
                    hits.push(path);
                }
            }
        }
        hits.sort();
        reported.insert(axis.as_str(), hits);
    }

    let mut report = Report::default();
    let mut genuine = 0;
    for (axis, hits) in &witnessed {
        let via = reported.get(axis.as_str()).cloned().unwrap_or_default();
        let more = |n: usize| {
            if n > 1 {
                format!(" (+{} more)", n - 1)
            } else {
                String::new()
            }
        };
        if let Some(first) = hits.first() {
            genuine += 1;
            report.out(format!(
                "  genuine-axis: {axis} witnessed by {first}{}",
                more(hits.len())
            ));
        } else if let Some(first) = via.first() {
            genuine += 1;
            report.out(format!(
                "  genuine-axis: {axis} witnessed by {first}{} (through the binary it drives)",
                more(via.len())
            ));
        } else {
            report.out(format!(
                "  genuine-axis: {axis} SYNTHETIC-ONLY -- no foreign-corpus witness"
            ));
        }
    }
    report.out(format!(
        "  genuine-axis: {genuine} of {} axis(es) have a foreign witness (floor {floor})",
        axes.len()
    ));
    let (rc, message) = decide(genuine, floor);
    failures.extend(message);
    for line in &failures {
        report.out(format!("  {line}"));
    }
    report.code = if failures.is_empty() { rc } else { 1 };
    Ok(report)
}

fn check(cx: &Context) -> Report {
    let corpus = match cx.corpus() {
        Ok(corpus) => corpus,
        Err(e) => return Report::refused(e.to_string()),
    };
    match run(corpus, GENUINE_AXIS_FLOOR) {
        Ok(report) => report,
        Err(e) => Report::refused(format!("genuine-axis: FAIL -- {e}")),
    }
}

/// The arms of the selftest: each its number, what it claims and whether it held.
fn arms() -> Vec<(usize, &'static str, bool)> {
    let mut out = Vec::new();
    let synthetic = concat!("wz-runtime-tokio/tests/synthetic.", "rs");
    let foreign = concat!("wz-integration-tests/tests/foreign.", "rs");
    let sources: Vec<(String, &str)> = vec![
        (
            synthetic.to_string(),
            "fn t() { assert_eq!(actions.negotiated_alpha(), 1); }",
        ),
        (
            foreign.to_string(),
            "fn t() { assert_eq!(actions.negotiated_beta(), 2); }",
        ),
    ];
    let corpus: BTreeSet<String> = [foreign.to_string()].into_iter().collect();
    let axes: Vec<Axis> = vec![
        (
            "ext:alpha".to_string(),
            "alpha".to_string(),
            vec![("negotiated_alpha".to_string(), None)],
        ),
        (
            "ext:beta".to_string(),
            "beta".to_string(),
            vec![("negotiated_beta".to_string(), None)],
        ),
    ];
    let got = join(&axes, &sources, &corpus);
    out.push((
        1,
        "an axis asserted ONLY in a non-corpus file is synthetic-only",
        got.get("ext:alpha").is_some_and(Vec::is_empty),
    ));
    out.push((
        2,
        "an axis asserted in a corpus file is genuine",
        got.get("ext:beta").map(Vec::as_slice) == Some(&[foreign.to_string()][..]),
    ));
    out.push((3, "below the floor is RED", decide(1, 2).0 == 1));
    out.push((4, "above the floor is RED", decide(3, 2).0 == 1));
    out.push((5, "at the floor is GREEN", decide(2, 2).0 == 0));
    let empty = join(&axes, &sources, &BTreeSet::new());
    out.push((
        6,
        "an EMPTY corpus witnesses nothing",
        empty.len() == 2 && empty.values().all(Vec::is_empty),
    ));

    let drives = concat!("wz-integration-tests/tests/drives.", "rs");
    let mentions = concat!("wz-integration-tests/tests/mentions.", "rs");
    let reported_sources: Vec<(String, &str)> = vec![
        (
            drives.to_string(),
            r#"fn t() { assert!(log.contains("gamma capability negotiated = true")); }"#,
        ),
        (
            mentions.to_string(),
            r#"fn t() { let _ = "gamma capability negotiated = true"; assert!(other); }"#,
        ),
    ];
    let reported_corpus: BTreeSet<String> = [drives.to_string(), mentions.to_string()]
        .into_iter()
        .collect();
    let demo =
        vec![r#"fn m() { log::info!("demo: gamma capability negotiated = {}", s.is_gamma()); }"#];
    let silent =
        vec![r#"fn m() { log::info!("demo: gamma capability negotiated = {}", s.other()); }"#];
    let driving: BTreeMap<String, Vec<String>> = [
        (drives.to_string(), vec!["demo".to_string()]),
        (mentions.to_string(), vec!["demo".to_string()]),
    ]
    .into_iter()
    .collect();
    let short_sources: Vec<(String, &str)> = vec![(
        drives.to_string(),
        r#"fn t() { assert!(log.contains("gamma = true")); }"#,
    )];
    let short = vec![r#"fn m() { log::info!("gamma = {}", s.is_gamma()); }"#];
    let of = |texts: &Vec<&'static str>| texts.clone();

    let (hits, unjoinable) = reported_witnesses(
        "is_gamma",
        &reported_sources,
        &reported_corpus,
        &driving,
        &|_| of(&demo),
    );
    out.push((
        7,
        "an axis read inside the binary a corpus test DRIVES is genuine",
        hits == [drives.to_string()] && unjoinable.is_empty(),
    ));
    out.push((
        8,
        "a corpus file that MENTIONS the line outside an assertion is not a witness",
        !hits.iter().any(|h| h == mentions),
    ));
    let none: (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
    out.push((
        9,
        "a binary that logs the line WITHOUT reading the accessor witnesses nothing",
        reported_witnesses(
            "is_gamma",
            &reported_sources,
            &reported_corpus,
            &driving,
            &|_| of(&silent),
        ) == none,
    ));
    let (hits, unjoinable) = reported_witnesses(
        "is_gamma",
        &short_sources,
        &[drives.to_string()].into_iter().collect(),
        &driving,
        &|_| of(&short),
    );
    out.push((
        10,
        "a report too SHORT to join is refused BY NAME rather than ignored",
        hits.is_empty() && unjoinable.len() == 1,
    ));
    out.push((
        11,
        "a driven binary's report in a NON-corpus file is not a witness",
        reported_witnesses(
            "is_gamma",
            &reported_sources,
            &BTreeSet::new(),
            &driving,
            &|_| of(&demo),
        ) == none,
    ));
    out
}

fn selftest() -> Report {
    let mut report = Report::default();
    for (n, what, ok) in arms() {
        report.out(format!(
            "  selftest arm {n} -- {what}: {}",
            if ok { "ok" } else { "FAIL" }
        ));
        if !ok {
            report.code = 1;
        }
    }
    report
}

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &GenuineAxisWitness;

/// The gate.
pub struct GenuineAxisWitness;

impl Gate for GenuineAxisWitness {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify genuine_axis_witness_gate")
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
        check(cx)
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match argv.first().map(String::as_str).unwrap_or("--check") {
            "--selftest" => selftest(),
            "--check" => check(cx),
            mode => {
                let mut report = Report::default();
                report.err(format!(
                    "genuine_axis_witness_gate: unknown argument {} -- use --check or --selftest",
                    py::py_repr_str(mode)
                ));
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
        assert_eq!(super::GATE.name(), "genuine_axis_witness_gate");
    }

    #[test]
    fn genuine_axis_selftest_arms_hold() {
        let arms = arms();
        assert_eq!(arms.len(), 11);
        for (n, what, ok) in arms {
            assert!(ok, "arm {n}: {what}");
        }
        let report = selftest();
        assert_eq!(report.code, 0);
        assert!(report.stdout.starts_with(
            "  selftest arm 1 -- an axis asserted ONLY in a non-corpus file is synthetic-only: ok\n"
        ));
    }

    #[test]
    fn genuine_axis_shared_head_wants_a_word() {
        assert_eq!(shared_head("demo: x = ", " = 1"), 0);
        assert_eq!(shared_head("demo: gamma = ", "gamma = true"), 8);
        assert_eq!(shared_head("ab", "xyz"), 0);
        assert_eq!(shared_head("é gam", "gam"), 3);
    }

    #[test]
    fn genuine_axis_names_a_short_report() {
        let drives = concat!("wz-integration-tests/tests/drives.", "rs").to_string();
        let sources = vec![(
            drives.clone(),
            r#"fn t() { assert!(log.contains("gamma = true")); }"#,
        )];
        let driving: BTreeMap<String, Vec<String>> = [(drives.clone(), vec!["demo".to_string()])]
            .into_iter()
            .collect();
        let (hits, unjoinable) = reported_witnesses(
            "is_gamma",
            &sources,
            &[drives].into_iter().collect(),
            &driving,
            &|_| vec![r#"fn m() { log::info!("gamma = {}", s.is_gamma()); }"#],
        );
        assert!(hits.is_empty());
        assert_eq!(
            unjoinable,
            [concat!(
                "genuine-axis: wz-integration-tests/tests/drives.",
                "rs asserts on 8 character(s) of demo's 'is_gamma' report 'gamma = ', below the 20 \
                 this join requires -- a report a test cannot be shown to be reading is not a witness"
            )]
        );
    }

    #[test]
    fn genuine_axis_the_ratchet_reds_both_ways() {
        assert_eq!(decide(8, 8), (0, None));
        assert!(decide(7, 8)
            .1
            .expect("below")
            .contains("LOST its genuine witness"));
        assert!(decide(9, 8)
            .1
            .expect("above")
            .contains("raise GENUINE_AXIS_FLOOR to 9 in this commit"));
    }

    #[test]
    fn genuine_axis_states_an_unknown_argument() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let report = GATE.main(&cx, &["--list".to_string()]);
        assert_eq!(report.code, 2);
        assert_eq!(
            report.stderr,
            "genuine_axis_witness_gate: unknown argument '--list' -- use --check or --selftest\n"
        );
    }

    #[test]
    fn genuine_axis_reads_the_macro_arguments_whole() {
        let text = r#"log::info!("a {} (b)", f(x)); log::warn!("c")"#;
        assert_eq!(
            macro_invocations(text, &LOG_OPEN_RE),
            [r#""a {} (b)", f(x)"#, r#""c""#]
        );
    }
}
