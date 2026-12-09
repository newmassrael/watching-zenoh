// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `facade-forward`: a facade feature must reach every runtime that can carry it.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as
//! `scripts/wz-verify.sh facade_forward_gate`. It is the port of the script of the same name,
//! whose output it gave byte for byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! `crates/wz` forwards its features to the runtime crates with cargo's optional-dependency
//! form, `<runtime>?/<f>`, which turns on nothing when that runtime is not in the build: a
//! forward that names one runtime leaves the feature inert on the other, while the facade still
//! offers it and nothing says so. So for each feature of `wz` that forwards to `<runtime>?/<f>`,
//! every runtime crate that declares a feature `f` must be forwarded too, and every runtime
//! forwarded must declare it. The population is derived rather than listed: a runtime that
//! cannot carry a capability does not declare its feature, and the rule does not reach it. The
//! feature tables come from `cargo metadata`, so no second reading of the manifest format can
//! disagree with cargo's.
//!
//! Differences from the script:
//! 1. A `cargo metadata` that cannot be run, exits non-zero or prints no JSON is a refusal on
//!    stderr, exit 1, where the script dies with a traceback (exit 1).
//! 2. A feature table whose member is not a string reads that member as no forward.

use std::collections::{BTreeMap, BTreeSet};

use wz_corpus::py::J;
use wz_corpus::Corpus;

use crate::gate::{Context, Gate, Origin, Reads, Report};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: true,
    paths: &[],
    env: &[],
    outside: &[],
};

const FACADE: &str = "wz";
/// The runtime crates the facade forwards into; a name that is no workspace member is a finding.
const RUNTIMES: [&str; 2] = ["wz-runtime-tokio", "wz-runtime-coop"];

/// Package name -> its `[features]` table: feature -> what it turns on.
type Features = BTreeMap<String, BTreeMap<String, Vec<String>>>;

fn workspace_features(corpus: &Corpus) -> Result<Features, String> {
    let run = corpus
        .cargo_metadata("crates", &["--no-deps", "--format-version", "1"])
        .map_err(|e| e.to_string())?;
    if run.code != Some(0) {
        let status = run
            .code
            .map_or_else(|| "a signal".to_string(), |c| c.to_string());
        return Err(format!(
            "Command '['cargo', 'metadata', '--no-deps', '--format-version', '1']' returned \
             non-zero exit status {status}."
        ));
    }
    let metadata = J::from_serde(run.json()?);
    let mut out = Features::new();
    if let Some(J::List(packages)) = metadata.get("packages") {
        for package in packages {
            let Some(name) = package.get("name").and_then(J::as_str) else {
                continue;
            };
            let mut table = BTreeMap::new();
            if let Some(J::Dict(features)) = package.get("features") {
                for (feature, body) in features {
                    let body = match body {
                        J::List(items) => items
                            .iter()
                            .filter_map(|i| i.as_str().map(str::to_string))
                            .collect(),
                        _ => Vec::new(),
                    };
                    table.insert(feature.clone(), body);
                }
            }
            out.insert(name.to_string(), table);
        }
    }
    Ok(out)
}

/// `(findings, population)`: the population is the number of forwards checked.
fn findings_from(feats: &Features) -> (Vec<String>, usize) {
    let empty = BTreeMap::new();
    let facade = feats.get(FACADE).unwrap_or(&empty);
    let present: Vec<&str> = RUNTIMES
        .into_iter()
        .filter(|r| feats.contains_key(*r))
        .collect();
    let mut out = Vec::new();
    for missing in RUNTIMES.into_iter().filter(|r| !feats.contains_key(*r)) {
        out.push(format!(
            "`{missing}` is named as a runtime crate but is not a workspace member, so this gate \
             would silently stop checking its forwards."
        ));
    }
    let mut population = 0;
    for (feat, body) in facade {
        let forwarded_by: BTreeSet<&str> = present
            .iter()
            .copied()
            .filter(|r| body.contains(&format!("{r}?/{feat}")))
            .collect();
        if forwarded_by.is_empty() {
            continue;
        }
        let carriers: BTreeSet<&str> = present
            .iter()
            .copied()
            .filter(|r| feats[*r].contains_key(feat))
            .collect();
        population += carriers.len();
        for r in carriers.difference(&forwarded_by) {
            out.push(format!(
                "`{FACADE}`'s `{feat}` does not forward to `{r}?/{feat}`, but `{r}` declares that \
                 feature. The optional-dep `?` makes this silently inert on that profile rather \
                 than an error: a consumer enabling `{feat}` on the {r} profile activates nothing \
                 and is told nothing."
            ));
        }
        for r in forwarded_by.difference(&carriers) {
            out.push(format!(
                "`{FACADE}`'s `{feat}` forwards to `{r}?/{feat}`, but `{r}` declares no such \
                 feature, so that arm can never activate."
            ));
        }
    }
    (out, population)
}

fn check(feats: &Features) -> Report {
    let (out, population) = findings_from(feats);
    let mut report = Report::default();
    if population == 0 {
        report.err(format!(
            "  facade-forward FAIL: read ZERO runtime forwards out of `{FACADE}`'s feature table. \
             Either the facade stopped forwarding or this reader did -- both make a green run \
             meaningless."
        ));
        report.code = 1;
        return report;
    }
    if !out.is_empty() {
        report.out(format!(
            "  facade-forward FAIL -- {} finding(s):",
            out.len()
        ));
        for f in &out {
            report.out(format!("    {f}"));
        }
        report.code = 1;
        return report;
    }
    report.out(format!(
        "  facade-forward: {population} runtime forward(s) checked across {} runtime crate(s); \
         every facade feature reaches every runtime that declares it",
        RUNTIMES.len()
    ));
    report
}

// ---- the selftest ----------------------------------------------------------------------------

/// One package's features: `[(feature, [forward])]`.
type Rows<'a> = &'a [(&'a str, &'a [&'a str])];

/// A feature table from `(package, [(feature, [forward])])`.
fn table(packages: &[(&str, Rows<'_>)]) -> Features {
    packages
        .iter()
        .map(|(name, features)| {
            let features = features
                .iter()
                .map(|(f, body)| (f.to_string(), body.iter().map(|b| b.to_string()).collect()))
                .collect();
            (name.to_string(), features)
        })
        .collect()
}

/// `(label, tables, findings wanted)`.
fn cases() -> Vec<(&'static str, Features, usize)> {
    const TOKIO_F: &[(&str, &[&str])] = &[("f", &[])];
    const OTHER: &[(&str, &[&str])] = &[("other", &[])];
    vec![
        (
            "both arms present -> clean",
            table(&[
                (
                    "wz",
                    &[("f", &["wz-runtime-tokio?/f", "wz-runtime-coop?/f"])],
                ),
                ("wz-runtime-tokio", TOKIO_F),
                ("wz-runtime-coop", TOKIO_F),
            ]),
            0,
        ),
        (
            "coop declares it, facade forwards tokio only -> the R2572 shape",
            table(&[
                ("wz", &[("f", &["wz-runtime-tokio?/f"])]),
                ("wz-runtime-tokio", TOKIO_F),
                ("wz-runtime-coop", TOKIO_F),
            ]),
            1,
        ),
        (
            "tokio declares it, facade forwards coop only",
            table(&[
                ("wz", &[("f", &["wz-runtime-coop?/f"])]),
                ("wz-runtime-tokio", TOKIO_F),
                ("wz-runtime-coop", TOKIO_F),
            ]),
            1,
        ),
        (
            "genuinely AP-only (coop does not declare it) -> silent, by design",
            table(&[
                ("wz", &[("f", &["wz-runtime-tokio?/f"])]),
                ("wz-runtime-tokio", TOKIO_F),
                ("wz-runtime-coop", OTHER),
            ]),
            0,
        ),
        (
            "forward naming a runtime that declares nothing -> dead arm",
            table(&[
                ("wz", &[("f", &["wz-runtime-coop?/f"])]),
                ("wz-runtime-tokio", TOKIO_F),
                ("wz-runtime-coop", OTHER),
            ]),
            2,
        ),
        (
            "a facade feature that forwards nowhere is not this gate's subject",
            table(&[
                ("wz", &[("f", &["dep:something"])]),
                ("wz-runtime-tokio", TOKIO_F),
                ("wz-runtime-coop", TOKIO_F),
            ]),
            0,
        ),
        (
            "a RUNTIMES name that is not a member is a finding, not a skip",
            table(&[
                ("wz", &[("f", &["wz-runtime-tokio?/f"])]),
                ("wz-runtime-tokio", TOKIO_F),
            ]),
            1,
        ),
    ]
}

fn selftest() -> Report {
    let mut report = Report::default();
    let mut failed = 0;
    for (name, feats, want) in cases() {
        let (got, _) = findings_from(&feats);
        let ok = got.len() == want;
        let mark = if ok { "ok" } else { "FAIL" };
        report.out(format!(
            "  [{mark}] {name}: {} finding(s), want {want}",
            got.len()
        ));
        if !ok {
            failed += 1;
            for g in &got {
                report.out(format!("        {g}"));
            }
        }
    }
    let (_, pop) = findings_from(&table(&[
        ("wz", &[("f", &["dep:x"])]),
        ("wz-runtime-tokio", &[("g", &[])]),
        ("wz-runtime-coop", &[("h", &[])]),
    ]));
    let ok = pop == 0;
    let mark = if ok { "ok" } else { "FAIL" };
    report.out(format!(
        "  [{mark}] a population of zero is detectable: pop={pop}"
    ));
    if !ok {
        failed += 1;
    }
    let verdict = if failed == 0 {
        "OK".to_string()
    } else {
        format!("{failed} FAILURE(S)")
    };
    report.out(format!("facade-forward selftest: {verdict}"));
    report.code = u8::from(failed > 0);
    report
}

/// The gate.
pub struct FacadeForwardGate;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &FacadeForwardGate;

impl Gate for FacadeForwardGate {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify facade_forward_gate")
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
        let feats = cx
            .corpus()
            .map_err(|e| e.to_string())
            .and_then(workspace_features);
        match feats {
            Ok(feats) => check(&feats),
            Err(e) => Report::refused(format!("  facade-forward FAIL: cargo metadata: {e}")),
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    /// The script's argv: `--selftest` anywhere in it, else the check.
    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        if argv.iter().any(|a| a == "--selftest") {
            return self.selftest(cx);
        }
        self.check(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn facade_forward_gate_selftest_passes_every_case() {
        let report = selftest();
        assert_eq!(report.code, 0, "{}", report.stdout);
        assert!(report.stdout.ends_with("facade-forward selftest: OK\n"));
    }

    #[test]
    fn facade_forward_gate_counts_each_case_as_the_script_does() {
        for (name, feats, want) in cases() {
            assert_eq!(findings_from(&feats).0.len(), want, "{name}");
        }
    }

    #[test]
    fn facade_forward_gate_refuses_a_population_of_zero() {
        let report = check(&table(&[
            ("wz", &[("f", &["dep:x"])]),
            ("wz-runtime-tokio", &[]),
            ("wz-runtime-coop", &[]),
        ]));
        assert_eq!(report.code, 1);
        assert!(report.stderr.contains("read ZERO runtime forwards"));
    }

    #[test]
    fn facade_forward_gate_names_the_inert_arm() {
        let report = check(&table(&[
            ("wz", &[("f", &["wz-runtime-tokio?/f"])]),
            ("wz-runtime-tokio", &[("f", &[])]),
            ("wz-runtime-coop", &[("f", &[])]),
        ]));
        assert_eq!(report.code, 1);
        assert!(report
            .stdout
            .contains("does not forward to `wz-runtime-coop?/f`"));
    }
}
