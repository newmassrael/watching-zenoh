// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `feature_closure.py`: the wz features cargo enables for a package, asked of cargo, and the one
//! reader of the `cargo build` invocations a lane script runs.
//!
//! The module's docstring states why cargo answers (`cargo tree -e features -f '{p}|{f}'`,
//! whose per-package feature list survives the tree's dedupe) and why the demo's closure is the
//! union over every lane that builds it. Its `__main__`, which prints one package's closure, is
//! a tool and is not ported.
//!
//! Deliberate differences:
//!
//! 1. `cargo tree` runs through the corpus ([`Corpus::cargo_tree`]), once per package and feature
//!    list for the corpus, where the script caches per process.
//! 2. A failure is an `Err` of the script's `RuntimeError` text; `scripts/run-ci.sh` missing from
//!    the corpus is one too, where the script dies on the exception.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use wz_corpus::py::{lstrip, split_ws, splitlines, strip, strip_chars};
use wz_corpus::pyre::{self, Re};
use wz_corpus::Corpus;

use crate::text::py_str_list;

const CRATES_DIR: &str = "crates";
const RUN_CI: &str = "scripts/run-ci.sh";

/// Only the wz packages carry atoms; third-party features are noise.
static WZ_ROW_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^(wz[a-z0-9-]*) v[^|]*\|(.*)$", pyre::NONE));

/// A `cargo build` invocation ends at the first shell operator.
static CARGO_BUILD: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"cargo build\b[^\n;&|)]*", pyre::NONE));

/// The wz features of `cargo tree -f '{p}|{f}'`'s output.
fn wz_features(stdout: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for line in splitlines(stdout) {
        let Some(m) = WZ_ROW_RE.match_(strip(line)) else {
            continue;
        };
        out.extend(
            m.g(2)
                .split(',')
                .filter(|f| !f.is_empty())
                .map(str::to_string),
        );
    }
    out
}

/// The set of wz feature names cargo enables when building `package` with `features`.
pub fn closure(
    corpus: &Corpus,
    package: &str,
    features: &[String],
) -> Result<BTreeSet<String>, String> {
    let joined = features.join(",");
    let mut args = vec![
        "-p", package, "-e", "features", "--prefix", "none", "-f", "{p}|{f}",
    ];
    if !features.is_empty() {
        args.extend(["--features", joined.as_str()]);
    }
    let run = corpus
        .cargo_tree(CRATES_DIR, &args)
        .map_err(|e| e.to_string())?;
    if run.code != Some(0) {
        return Err(format!(
            "cargo tree failed for {package}: {}",
            strip(&run.stderr)
        ));
    }
    Ok(wz_features(&run.stdout))
}

/// One `cargo build`: its character offset in the text, its package and its features (empty
/// for a build that names none).
pub type Build = (usize, Option<String>, Vec<String>);

/// The features of one `--features` value.
fn feature_list(value: &str) -> Vec<String> {
    strip_chars(value, "\"'")
        .split(',')
        .filter(|f| !f.is_empty())
        .map(str::to_string)
        .collect()
}

/// Every `cargo build` in `text`, a continued line read as one line and a build on a comment
/// line skipped.
pub fn cargo_builds(text: &str) -> Vec<Build> {
    let joined = text.replace("\\\n", "  ");
    let mut out = Vec::new();
    for m in CARGO_BUILD.finditer(&joined) {
        let start = m.start();
        let line_start = text[..start].rfind('\n').map_or(0, |i| i + 1);
        if lstrip(&text[line_start..start]).starts_with('#') {
            continue;
        }
        let toks = split_ws(m.whole());
        let mut pkg = None;
        let mut feats = Vec::new();
        for (j, tok) in toks.iter().enumerate() {
            let next = toks.get(j + 1);
            if matches!(*tok, "-p" | "--package") && next.is_some() {
                pkg = next.map(|p| p.to_string());
            } else if *tok == "--features" && next.is_some() {
                feats = next.map(|f| feature_list(f)).unwrap_or_default();
            } else if let Some(value) = tok.strip_prefix("--features=") {
                feats = feature_list(value);
            }
        }
        out.push((text[..start].chars().count(), pkg, feats));
    }
    out
}

/// Every `--features` set `scripts/run-ci.sh` builds wz-ap-demo with, unioned and sorted.
pub fn ap_demo_lane_features(corpus: &Corpus) -> Result<Vec<String>, String> {
    let text = corpus
        .text(RUN_CI)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("{RUN_CI}: cannot be read"))?;
    let mut feats = BTreeSet::new();
    for (offset, pkg, build_feats) in cargo_builds(text) {
        if pkg.as_deref() != Some("wz-ap-demo") {
            continue;
        }
        let unresolved: Vec<&String> = build_feats.iter().filter(|f| f.contains('$')).collect();
        if !unresolved.is_empty() {
            return Err(format!(
                "run-ci.sh offset {offset} builds wz-ap-demo with a shell-assembled feature list \
                 {}; the lane feature union cannot resolve it",
                py_str_list(&unresolved)
            ));
        }
        feats.extend(build_feats);
    }
    Ok(feats.into_iter().collect())
}

/// The closure of a binary a corpus test drives: the demo's over every lane's features, each C
/// ABI artifact's as the facade build that emits it.
pub fn binary_closure(corpus: &Corpus, binary: &str) -> Result<BTreeSet<String>, String> {
    match binary {
        "wz-ap-demo" => closure(corpus, "wz-ap-demo", &ap_demo_lane_features(corpus)?),
        "wz-capi-pico" => closure(corpus, "wz", &["api-compat-pico".to_string()]),
        "wz-capi-c" => closure(corpus, "wz", &["api-compat-c".to_string()]),
        _ => closure(corpus, binary, &[]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strs(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn feature_closure_reads_each_build_of_a_lane() {
        let text = concat!(
            "cd crates && cargo build -p wz-a --features x,y && cargo build -p wz-b\n",
            "  # cargo build -p wz-commented --features z\n",
            "cargo build --release --package wz-c --features \\\n",
            "    \"p,wz/transport-stats\" --bin d\n",
            "cargo build -p wz-d --features=q,,r; echo done\n",
            "cargo build -p\n",
        );
        let builds = cargo_builds(text);
        assert_eq!(
            builds,
            vec![
                (13, Some("wz-a".to_string()), strs(&["x", "y"])),
                (51, Some("wz-b".to_string()), Vec::new()),
                (
                    116,
                    Some("wz-c".to_string()),
                    strs(&["p", "wz/transport-stats"])
                ),
                (201, Some("wz-d".to_string()), strs(&["q", "r"])),
                (248, None, Vec::new()),
            ]
        );
    }

    #[test]
    fn feature_closure_counts_an_offset_in_characters() {
        let builds = cargo_builds("# \u{e9}\ncargo build -p wz-x\n");
        assert_eq!(builds, vec![(4, Some("wz-x".to_string()), Vec::new())]);
    }

    #[test]
    fn feature_closure_unions_the_demo_lanes_and_refuses_a_shell_list() {
        let corpus = Corpus::in_memory([(
            RUN_CI,
            "cargo build -p wz-ap-demo --features b,a\ncargo build -p wz-ap-demo --features \
             a,c\ncargo build -p wz-other --features z\n",
        )]);
        assert_eq!(
            ap_demo_lane_features(&corpus).unwrap(),
            strs(&["a", "b", "c"])
        );
        let shell = Corpus::in_memory([(
            RUN_CI,
            "x\ncargo build -p wz-ap-demo --features \"$feats\"\n",
        )]);
        assert_eq!(
            ap_demo_lane_features(&shell).expect_err("a shell list"),
            "run-ci.sh offset 2 builds wz-ap-demo with a shell-assembled feature list ['$feats']; \
             the lane feature union cannot resolve it"
        );
        let none = Corpus::in_memory([("README.md", "x\n")]);
        assert_eq!(
            ap_demo_lane_features(&none).expect_err("no lane script"),
            "scripts/run-ci.sh: cannot be read"
        );
    }

    #[test]
    fn feature_closure_takes_the_wz_rows_of_the_tree() {
        let stdout = "wz-a v0.1.0 (/r/crates/a)|default,x\nserde v1.0.0|std\n  wz-b v0.1.0|\nwz-c \
                      v0.1.0 (/r)|y,,z\nwzz|q\n";
        assert_eq!(
            wz_features(stdout),
            ["default", "x", "y", "z"]
                .iter()
                .map(|s| s.to_string())
                .collect()
        );
    }
}
