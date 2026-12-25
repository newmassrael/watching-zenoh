// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `capi-c-config-verdict-population`: every config-defect variant is reached through the C doors,
//! with the population derived from the enums that define them.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! capi_c_config_verdict_population`. It is the port of the script of the same name, whose output
//! it gave byte for byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! Every config-defect variant is reached through the C doors. The variants are the members of
//! `ConfigDefect` and `TopologyDefect`, read from the one tracked file that defines each; the
//! reached ones are the variant names the `wz-capi-c` test sources assert on. The check is a plain
//! difference with nothing to excuse: a variant no C-door test reaches is a finding, and an empty
//! population on either side fails.
//!
//! # Differences from the script
//!
//! 1. The files read are the corpus's: the tracked files and the untracked ones git does not
//!    ignore, where the Python asks `git ls-files` (tracked only).
//! 2. A test file is read when its path relative to the root names `config_verdict`; the Python
//!    tests the absolute path, so a checkout under a directory named that way reads every file.
//! 3. The selftest's parse failure prints the names sorted, where Python's set order follows the
//!    string hash.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::text::py_str;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &[],
};

const ENUMS: [&str; 2] = ["ConfigDefect", "TopologyDefect"];
/// The directory of the configuration reader, whose source defines both enums.
fn enum_search() -> &'static str {
    let source = crate::pylib::config_reader_source::ZENOH_CONFIG_RS;
    source.rsplit_once('/').map_or(source, |(dir, _)| dir)
}
const TEST_SEARCH: &str = "crates/wz-capi-c";

static DOC_COMMENT: LazyLock<Re> = LazyLock::new(|| Re::new(r"///[^\n]*", pyre::NONE));
static LINE_COMMENT: LazyLock<Re> = LazyLock::new(|| Re::new(r"//[^\n]*", pyre::NONE));
static VARIANT: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^\s{4}([A-Z][A-Za-z0-9]*)\s*[\{\(,]", pyre::M));
static LITERAL: LazyLock<Re> = LazyLock::new(|| Re::new(r#""([A-Z][A-Za-z0-9]*)""#, pyre::NONE));

/// The `.rs` files under a pathspec directory, with their text read with replacement.
fn rust_files(corpus: &Corpus, dir: &str) -> Vec<(String, String)> {
    let prefix = format!("{dir}/");
    corpus
        .entries_in(&[format!("{prefix}**/*.rs")])
        .map(|(path, _)| path)
        .filter(|p| p.starts_with(&prefix) && p.ends_with(".rs"))
        .filter_map(|p| {
            let bytes = corpus.read(p).ok().flatten()?;
            Some((
                p.clone(),
                py::universal_newlines(&String::from_utf8_lossy(bytes)),
            ))
        })
        .collect()
}

/// The variant names of an enum body: comments dropped, then each four-space-indented member.
pub fn variant_names(body: &str) -> BTreeSet<String> {
    let body = DOC_COMMENT.sub_str(body, "");
    let body = LINE_COMMENT.sub_str(&body, "");
    VARIANT.findall(&body).into_iter().collect()
}

fn enum_pattern(name: &str) -> Re {
    Re::new(&format!(r"pub enum {name}\s*\{{(.*?)\n\}}\n"), pyre::S)
}

/// The members of `name` and the one file that defines it; Err is the derivation that cannot be
/// made.
pub fn variants_of(corpus: &Corpus, name: &str) -> Result<(BTreeSet<String>, String), String> {
    let pattern = enum_pattern(name);
    let found: Vec<(String, String)> = rust_files(corpus, enum_search())
        .into_iter()
        .filter_map(|(path, text)| {
            pattern
                .search(&text)
                .map(|m| (path.clone(), m.g(1).to_string()))
        })
        .collect();
    if found.len() != 1 {
        return Err(format!(
            "expected exactly ONE tracked definition of `{name}`, found {}. Zero means it moved and this gate is aimed at nothing; more than one is a second copy of the population.",
            found.len()
        ));
    }
    let (path, body) = &found[0];
    let names = variant_names(body);
    if names.is_empty() {
        return Err(format!(
            "`{name}` is defined in {path} but no variant parsed out of its body. A population read from nothing is not a population."
        ));
    }
    Ok((names, path.clone()))
}

/// Variant names the C-door tests assert on.
pub fn reached(corpus: &Corpus) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for (path, text) in rust_files(corpus, TEST_SEARCH) {
        if !path.contains("config_verdict") && !text.contains("config_verdict") {
            continue;
        }
        names.extend(LITERAL.findall(&text));
    }
    names
}

fn fatal(message: String) -> Report {
    Report::refused(format!(
        "capi-c-config-verdict-population: FAIL -- {message}"
    ))
}

/// The check over a tree.
pub fn run(corpus: &Corpus) -> Report {
    let mut findings = Vec::new();
    let mut total = 0;
    let reached_names = reached(corpus);
    if reached_names.is_empty() {
        findings.push("no variant name found in any `wz-capi-c` test source. The test reader has stopped working, so its agreement with the enums means nothing.".to_string());
    }
    for name in ENUMS {
        let (names, path) = match variants_of(corpus, name) {
            Ok(found) => found,
            Err(message) => return fatal(message),
        };
        total += names.len();
        for variant in names.difference(&reached_names) {
            findings.push(format!(
                "{name}::{variant} ({path}) is reached by no C-door test. A caller can be handed this verdict and nothing here has ever seen the door produce it. Add a case that drives it, or -- if it is genuinely unreachable through the C surface -- WIDEN THE SURFACE until it is, the way R2300 added the external-listener door rather than an exemption."
            ));
        }
    }
    if total == 0 {
        findings.push("no variant parsed from any enum, so there is no population".to_string());
    }
    if !findings.is_empty() {
        let mut report = Report::refused("capi-c-config-verdict-population: FAIL");
        for f in findings {
            report.err(format!("  {f}"));
        }
        return report;
    }
    let mut report = Report::default();
    report.out(format!(
        "capi-c-config-verdict-population: OK -- {total} defect variant(s) across {} enum(s), each reached by a C-door test",
        ENUMS.len()
    ));
    report
}

const PROBE: &str = "\npub enum Probe {\n    /// Mentions OnlyInProse and must not add it.\n    WithFields {\n        thing: String,\n    },\n    Tuple(String),\n    Unit,\n}\n";

/// The probe enum's variant names, as the selftest parses them.
fn probe_names() -> BTreeSet<String> {
    let body = enum_pattern("Probe")
        .search(PROBE)
        .map_or(String::new(), |m| m.g(1).to_string());
    variant_names(&body)
}

/// The selftest over a tree.
pub fn selftest(corpus: &Corpus) -> Report {
    let names = probe_names();
    let want: BTreeSet<String> = ["WithFields", "Tuple", "Unit"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    if names != want {
        let items: Vec<String> = names.iter().map(|n| py_str(n)).collect();
        let repr = if items.is_empty() {
            "set()".to_string()
        } else {
            format!("{{{}}}", items.join(", "))
        };
        return Report::refused(format!("selftest: variant parse gave {repr}"));
    }
    let mut report = Report::default();
    for name in ENUMS {
        match variants_of(corpus, name) {
            Ok((found, path)) => report.out(format!(
                "  selftest: {name} -> {} variant(s) in {path}",
                found.len()
            )),
            Err(message) => {
                let mut failed = fatal(message);
                failed.stdout = report.stdout;
                return failed;
            }
        }
    }
    report.out("capi-c-config-verdict-population: selftest OK");
    report
}

/// The gate.
pub struct CapiCConfigVerdictPopulation;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &CapiCConfigVerdictPopulation;

impl Gate for CapiCConfigVerdictPopulation {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify capi_c_config_verdict_population")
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
            Err(e) => fatal(e.to_string()),
        }
    }

    fn selftest(&self, cx: &Context) -> Report {
        match cx.corpus() {
            Ok(corpus) => selftest(corpus),
            Err(e) => fatal(e.to_string()),
        }
    }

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

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "capi_c_config_verdict_population");
    }

    const ENUMS_RS: &str = "pub enum ConfigDefect {\n    /// Names Ghost in prose.\n    BadKey { key: String },\n    BadValue(String),\n}\n\npub enum TopologyDefect {\n    Loop,\n    // Orphan was dropped\n    Island,\n}\n";

    fn corpus(tests: &str) -> Corpus {
        Corpus::in_memory([
            ("crates/wz-open-plan/src/zenoh_config.rs", ENUMS_RS),
            ("crates/wz-capi-c/tests/config_verdict.rs", tests),
            ("crates/wz-capi-c/tests/other.rs", "\"Island\""),
        ])
    }

    #[test]
    fn capi_c_config_verdict_population_selftest_parses_every_declaration_shape() {
        assert_eq!(
            probe_names().into_iter().collect::<Vec<_>>(),
            ["Tuple", "Unit", "WithFields"]
        );
    }

    #[test]
    fn capi_c_config_verdict_population_passes_when_every_variant_is_reached() {
        let report = run(&corpus("\"BadKey\" \"BadValue\" \"Loop\" \"Island\""));
        assert_eq!(
            (report.code, report.stdout.as_str()),
            (0, "capi-c-config-verdict-population: OK -- 4 defect variant(s) across 2 enum(s), each reached by a C-door test\n")
        );
    }

    #[test]
    fn capi_c_config_verdict_population_fails_a_variant_no_test_names() {
        let report = run(&corpus("\"BadKey\" \"BadValue\" \"Loop\""));
        assert_eq!(report.code, 1);
        let lines: Vec<&str> = report.stderr.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[1].starts_with(
            "  TopologyDefect::Island (crates/wz-open-plan/src/zenoh_config.rs) is reached by no C-door test."
        ));
    }

    #[test]
    fn capi_c_config_verdict_population_refuses_a_missing_or_doubled_enum() {
        let none = run(&Corpus::in_memory([(
            "crates/wz-capi-c/tests/config_verdict.rs",
            "\"A\"",
        )]));
        assert_eq!(none.code, 1);
        assert!(none
            .stderr
            .starts_with("capi-c-config-verdict-population: FAIL -- expected exactly ONE tracked definition of `ConfigDefect`, found 0."));
        let twice = run(&Corpus::in_memory([
            ("crates/wz-open-plan/src/a.rs", ENUMS_RS),
            ("crates/wz-open-plan/src/b.rs", ENUMS_RS),
        ]));
        assert!(twice.stderr.contains("found 2."));
    }
}
