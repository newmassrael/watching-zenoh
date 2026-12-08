// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `dissect-feature-census`: the codec space against the set the `dissect` feature selects.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh dissect_feature_census`.
//! It is the port of the script of the same name, whose output it gave byte for byte; that script
//! is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! The `dissect` feature selects the whole codec space. Every `codec-*` feature `wz-codecs`
//! declares is selected by `dissect` or excluded with a reason in [`EXCLUDED`], and no exclusion is
//! stale; both sides are read from `cargo metadata`, so a new codec feature is a finding until
//! someone decides it. A MID whose codec is not in the build has a walker no generated codec
//! confirms.
//!
//! The script reads no argument and has no `--selftest`: whatever its argv, it runs the census.
//! So this gate's `main` runs it for any argv, and its `selftest` is the census too; the rules
//! are driven over fixtures by the cargo tests below.
//!
//! # Differences from the script
//!
//! 1. The feature tables come from `Corpus::cargo_metadata` run in `crates/` with
//!    `--format-version=1 --no-deps`, where the script names `--manifest-path crates/Cargo.toml`
//!    from its own directory: the same workspace, read once per process for every gate that asks.
//! 2. A cargo that cannot be started ends with `dissect-feature-census: <the corpus's error>`,
//!    where the script says `cargo is not on PATH`; a cargo ended by a signal is reported as
//!    `rc=None`, where the script prints the negative signal number; output that is not JSON
//!    ends here with `dissect-feature-census: <the parse error>`, exit 1, where the script ends
//!    with a traceback. The two package names are reported missing from
//!    `<root>/crates/Cargo.toml` as the script reports them.

use std::collections::{BTreeMap, BTreeSet};

use wz_corpus::py::J;

use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::text::py_str;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: true,
    paths: &[],
    env: &[],
    outside: &["the location of the tree"],
};

const CODECS_PACKAGE: &str = "wz-codecs";
const SESSION_PACKAGE: &str = "wz-session-core";
/// The feature whose doc makes the "reads every message it sees" claim.
const SURFACE: &str = "dissect";
/// The `codec-*` features `dissect` deliberately does not select, each with its reason.
const EXCLUDED: &[(&str, &str)] = &[(
    "codec-serial",
    "LINK framing, not a zenoh message: the COBS + CRC32 envelope zenoh-pico wraps its serial \
     link in. It carries no MID and sits outside the dissector's transport / network / zenoh / \
     scouting spaces by design -- the same ground on which wz-verify dissect_name_census carries \
     `crc32` as awaiting no walker. A serial capture would also need a link type to arrive \
     through, and there is no standard DLT for one",
)];

/// A package's `[features]` table, as cargo reads it.
type Features = BTreeMap<String, Vec<String>>;

/// Every workspace member's feature table, from `cargo metadata`'s JSON.
fn tables_of(md: &J) -> Result<BTreeMap<String, Features>, String> {
    let Some(J::List(packages)) = md.get("packages") else {
        return Err("the metadata has no `packages` list".to_string());
    };
    let mut out = BTreeMap::new();
    for package in packages {
        let name = package
            .get("name")
            .and_then(J::as_str)
            .ok_or("a package has no name")?;
        let mut features = Features::new();
        if let Some(J::Dict(table)) = package.get("features") {
            for (feature, entries) in table {
                let entries = match entries {
                    J::List(list) => list
                        .iter()
                        .filter_map(|e| e.as_str().map(str::to_string))
                        .collect(),
                    _ => Vec::new(),
                };
                features.insert(feature.clone(), entries);
            }
        }
        out.insert(name.to_string(), features);
    }
    Ok(out)
}

/// The text after a `wz-codecs/` or `wz-codecs?/` prefix.
fn into_codecs(entry: &str) -> Option<&str> {
    entry
        .strip_prefix("wz-codecs/")
        .or_else(|| entry.strip_prefix("wz-codecs?/"))
}

/// The `codec-*` features `root` selects, transitively, and every forwarder that forwards to
/// another name.
fn selected_codec_features(
    features: &Features,
    root: &str,
) -> Result<(BTreeSet<String>, Vec<String>), String> {
    if !features.contains_key(root) {
        return Err(format!("'{SESSION_PACKAGE} has no `{root}` feature'"));
    }
    let none = Vec::new();
    let mut resolved = BTreeSet::new();
    let mut mismatched = Vec::new();
    let mut seen = BTreeSet::new();
    let mut pending = vec![root.to_string()];
    while let Some(name) = pending.pop() {
        if !seen.insert(name.clone()) {
            continue;
        }
        for entry in features.get(&name).unwrap_or(&none) {
            if let Some(sub) = into_codecs(entry) {
                if sub.starts_with("codec-") {
                    resolved.insert(sub.to_string());
                }
                continue;
            }
            if entry.starts_with("dep:") || entry.contains('/') {
                continue;
            }
            if entry.starts_with("codec-") {
                let forwarded: BTreeSet<String> = features
                    .get(entry)
                    .unwrap_or(&none)
                    .iter()
                    .filter_map(|e| into_codecs(e).map(str::to_string))
                    .collect();
                if !forwarded.contains(entry) {
                    let to = if forwarded.is_empty() {
                        "nothing".to_string()
                    } else {
                        let names: Vec<String> = forwarded.iter().map(|f| py_str(f)).collect();
                        format!("[{}]", names.join(", "))
                    };
                    mismatched.push(format!(
                        "{} forwards to {to}, not to 'wz-codecs/{entry}'",
                        py_str(entry)
                    ));
                }
                resolved.extend(forwarded.into_iter().filter(|f| f.starts_with("codec-")));
            }
            pending.push(entry.clone());
        }
    }
    Ok((resolved, mismatched))
}

/// The census over the feature tables; `manifest` names the workspace manifest.
fn census(tables: &BTreeMap<String, Features>, manifest: &str) -> Report {
    for package in [CODECS_PACKAGE, SESSION_PACKAGE] {
        if !tables.contains_key(package) {
            return Report::refused(format!(
                "dissect-feature-census: {} is not a member of {manifest}",
                py_str(package)
            ));
        }
    }
    let exposed: BTreeSet<String> = tables[CODECS_PACKAGE]
        .keys()
        .filter(|name| name.starts_with("codec-"))
        .cloned()
        .collect();
    if exposed.is_empty() {
        return Report::refused(format!(
            "dissect-feature-census: found NO codec-* feature in {CODECS_PACKAGE} -- the read is \
             broken, not the manifest"
        ));
    }
    let (selected, mismatched) = match selected_codec_features(&tables[SESSION_PACKAGE], SURFACE) {
        Ok(found) => found,
        Err(e) => return Report::refused(format!("dissect-feature-census: {e}")),
    };
    let excluded: BTreeSet<String> = EXCLUDED.iter().map(|(n, _)| n.to_string()).collect();
    let mut failures = mismatched;
    for name in exposed
        .iter()
        .filter(|n| !selected.contains(*n) && !excluded.contains(*n))
    {
        failures.push(format!(
            "wz-codecs exposes {} and `{SURFACE}` neither selects it nor declares why not. A \
             dissector missing a codec still WALKS that MID (the walkers are hand-written) but \
             has no independent decoder to be judged against -- add it to the feature list, or \
             to EXCLUDED with the reason it is outside the dissector's message space",
            py_str(name)
        ));
    }
    for name in excluded.intersection(&selected) {
        failures.push(format!(
            "{} is declared EXCLUDED but `{SURFACE}` selects it -- delete the EXCLUDED entry",
            py_str(name)
        ));
    }
    for name in excluded.difference(&exposed) {
        failures.push(format!(
            "{} is declared EXCLUDED but wz-codecs no longer exposes it -- delete the EXCLUDED \
             entry",
            py_str(name)
        ));
    }
    for name in selected.difference(&exposed) {
        failures.push(format!(
            "`{SURFACE}` selects {}, which wz-codecs does not expose",
            py_str(name)
        ));
    }
    let mut report = Report::default();
    report.out(format!(
        "dissect-feature-census: {} codec feature(s) exposed, {} selected by `{SURFACE}`, {} \
         declared outside its message space",
        exposed.len(),
        selected.intersection(&exposed).count(),
        EXCLUDED.len()
    ));
    if !failures.is_empty() {
        report.code = 1;
        for line in failures {
            report.err(format!("  FAIL {line}"));
        }
    }
    report
}

fn run(cx: &Context) -> Report {
    let fail = |e: String| Report::refused(format!("dissect-feature-census: {e}"));
    let corpus = match cx.corpus() {
        Ok(corpus) => corpus,
        Err(e) => return fail(e.to_string()),
    };
    let md = match corpus.cargo_metadata("crates", &["--format-version=1", "--no-deps"]) {
        Ok(md) => md,
        Err(e) => return fail(e.to_string()),
    };
    if md.code != Some(0) {
        let rc = md.code.map_or("None".to_string(), |c| c.to_string());
        let stderr = wz_corpus::py::strip(&md.stderr);
        let stderr = if stderr.is_empty() {
            "<no stderr>"
        } else {
            stderr
        };
        return fail(format!("`cargo metadata` failed (rc={rc}): {stderr}"));
    }
    let tables = match md.json().and_then(|v| tables_of(&J::from_serde(v))) {
        Ok(tables) => tables,
        Err(e) => return fail(e),
    };
    let manifest = cx.root().join("crates").join("Cargo.toml");
    census(&tables, &manifest.display().to_string())
}

/// The gate.
pub struct DissectFeatureCensus;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &DissectFeatureCensus;

impl Gate for DissectFeatureCensus {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify dissect_feature_census")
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
        run(cx)
    }

    /// The script has no selftest: `--selftest` runs its census.
    fn selftest(&self, cx: &Context) -> Report {
        run(cx)
    }

    /// The script reads no argument.
    fn main(&self, cx: &Context, _argv: &[String]) -> Report {
        run(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "dissect_feature_census");
    }

    fn features(rows: &[(&str, &[&str])]) -> Features {
        rows.iter()
            .map(|(name, entries)| {
                (
                    name.to_string(),
                    entries.iter().map(|e| e.to_string()).collect(),
                )
            })
            .collect()
    }

    fn tables(codecs: Features, session: Features) -> BTreeMap<String, Features> {
        BTreeMap::from([
            (CODECS_PACKAGE.to_string(), codecs),
            (SESSION_PACKAGE.to_string(), session),
        ])
    }

    fn codecs() -> Features {
        features(&[
            ("default", &[]),
            ("codec-frame", &[]),
            ("codec-join", &[]),
            ("codec-serial", &[]),
        ])
    }

    #[test]
    fn dissect_feature_census_follows_both_forms_transitively() {
        let session = features(&[
            ("dissect", &["wz-codecs/codec-frame", "walk", "dep:extra"]),
            ("walk", &["codec-join", "other/thing"]),
            ("codec-join", &["wz-codecs?/codec-join"]),
        ]);
        let (selected, mismatched) = selected_codec_features(&session, SURFACE).unwrap();
        assert_eq!(
            selected,
            BTreeSet::from(["codec-frame".to_string(), "codec-join".to_string()])
        );
        assert!(mismatched.is_empty());
        let report = census(&tables(codecs(), session), "/r/crates/Cargo.toml");
        assert_eq!(report.code, 0, "{}", report.stderr);
        assert_eq!(
            report.stdout,
            "dissect-feature-census: 3 codec feature(s) exposed, 2 selected by `dissect`, 1 \
             declared outside its message space\n"
        );
    }

    #[test]
    fn dissect_feature_census_refuses_each_invariant() {
        let session = features(&[
            (
                "dissect",
                &[
                    "codec-join",
                    "wz-codecs/codec-serial",
                    "wz-codecs/codec-ghost",
                ],
            ),
            ("codec-join", &["wz-codecs/codec-frame"]),
        ]);
        let mut codecs = codecs();
        codecs.insert("codec-scout".to_string(), Vec::new());
        let report = census(&tables(codecs, session), "/r/crates/Cargo.toml");
        assert_eq!(report.code, 1);
        assert_eq!(
            report.stderr,
            "  FAIL 'codec-join' forwards to ['codec-frame'], not to 'wz-codecs/codec-join'\n\
             \x20 FAIL wz-codecs exposes 'codec-join' and `dissect` neither selects it nor \
             declares why not. A dissector missing a codec still WALKS that MID (the walkers are \
             hand-written) but has no independent decoder to be judged against -- add it to the \
             feature list, or to EXCLUDED with the reason it is outside the dissector's message \
             space\n\
             \x20 FAIL wz-codecs exposes 'codec-scout' and `dissect` neither selects it nor \
             declares why not. A dissector missing a codec still WALKS that MID (the walkers are \
             hand-written) but has no independent decoder to be judged against -- add it to the \
             feature list, or to EXCLUDED with the reason it is outside the dissector's message \
             space\n\
             \x20 FAIL 'codec-serial' is declared EXCLUDED but `dissect` selects it -- delete \
             the EXCLUDED entry\n\
             \x20 FAIL `dissect` selects 'codec-ghost', which wz-codecs does not expose\n"
        );
    }

    #[test]
    fn dissect_feature_census_refuses_a_broken_read() {
        let no_codec = census(
            &tables(features(&[("default", &[])]), features(&[("dissect", &[])])),
            "/r/crates/Cargo.toml",
        );
        assert_eq!(
            no_codec.stderr,
            "dissect-feature-census: found NO codec-* feature in wz-codecs -- the read is \
             broken, not the manifest\n"
        );
        let no_surface = census(&tables(codecs(), features(&[])), "/r/crates/Cargo.toml");
        assert_eq!(
            no_surface.stderr,
            "dissect-feature-census: 'wz-session-core has no `dissect` feature'\n"
        );
        let missing = census(&BTreeMap::new(), "/r/crates/Cargo.toml");
        assert_eq!(
            missing.stderr,
            "dissect-feature-census: 'wz-codecs' is not a member of /r/crates/Cargo.toml\n"
        );
        let stale = census(
            &tables(
                features(&[("codec-frame", &[])]),
                features(&[("dissect", &["wz-codecs/codec-frame"])]),
            ),
            "m",
        );
        assert_eq!(
            stale.stderr,
            "  FAIL 'codec-serial' is declared EXCLUDED but wz-codecs no longer exposes it -- \
             delete the EXCLUDED entry\n"
        );
    }

    #[test]
    fn dissect_feature_census_reads_cargo_s_json() {
        let package = |name: &str, feature: &str, entries: &[&str]| {
            J::Dict(vec![
                ("name".to_string(), J::s(name)),
                (
                    "features".to_string(),
                    J::Dict(vec![(
                        feature.to_string(),
                        J::strs(entries.iter().copied()),
                    )]),
                ),
            ])
        };
        let md = J::Dict(vec![(
            "packages".to_string(),
            J::List(vec![
                package("wz-codecs", "codec-a", &[]),
                package("wz-session-core", "dissect", &["codec-a"]),
            ]),
        )]);
        let tables = tables_of(&md).unwrap();
        assert_eq!(
            tables["wz-session-core"]["dissect"],
            vec!["codec-a".to_string()]
        );
        assert!(tables_of(&J::Dict(Vec::new())).is_err());
    }
}
