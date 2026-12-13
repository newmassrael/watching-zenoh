// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The enabled-feature closure of a package, and the one reader of the builds run-ci.sh runs:
//! the port of `scripts/lib/feature_closure.py`.
//!
//! Differences:
//! 1. `cargo tree` is the corpus's run ([`Corpus::cargo_tree`]), held once per package and feature
//!    list as the script's `lru_cache` holds it. A cargo that cannot be started, or a corpus with no
//!    work tree, is an error handed back, where the script raises from `subprocess`.
//! 2. An offset is a byte offset into the text, where the script's is a character offset; every
//!    caller compares offsets of one text, which order the same either way, and the one message
//!    that prints an offset prints the character offset.
//! 3. A run-ci.sh the tree does not hold is an error handed back, where the script raises
//!    `FileNotFoundError`.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

use crate::text::py_str_list;

/// The workspace's directory, the root, where cargo reads its graph.
pub const WORKSPACE_DIR: &str = "";
pub const RUN_CI: &str = "scripts/run-ci.sh";

/// Only the wz packages carry atoms; third-party features are noise.
static WZ_ROW: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^(wz[a-z0-9-]*) v[^|]*\|(.*)$", pyre::NONE));

/// A `cargo build` ends at the first shell operator, so two builds chained by `&&` are two.
static CARGO_BUILD: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"cargo build\b[^\n;&|)]*", pyre::NONE));

/// One `cargo build`: its offset, its package (none when it names none) and its features (empty
/// when it names none).
pub type Build = (usize, Option<String>, Vec<String>);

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
        .cargo_tree(WORKSPACE_DIR, &args)
        .map_err(|e| e.to_string())?;
    if run.code != Some(0) {
        return Err(format!(
            "cargo tree failed for {package}: {}",
            py::strip(&run.stderr)
        ));
    }
    Ok(wz_features(&run.stdout))
}

/// The wz features of `cargo tree -f '{p}|{f}'`'s output.
fn wz_features(stdout: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for line in py::splitlines(stdout) {
        if let Some(m) = WZ_ROW.match_(py::strip(line)) {
            out.extend(
                m.g(2)
                    .split(',')
                    .filter(|f| !f.is_empty())
                    .map(str::to_string),
            );
        }
    }
    out
}

/// Every `cargo build` in `text`, in order. A continued line is joined with two spaces in
/// place of the backslash and the line break, so every offset is an offset into `text` itself; a
/// build on a comment line is none; `/` stays in a feature (a dependency's feature).
pub fn cargo_builds(text: &str) -> Vec<Build> {
    let joined = text.replace("\\\n", "  ");
    let mut out = Vec::new();
    for m in CARGO_BUILD.finditer(&joined) {
        let line_start = text[..m.start()].rfind('\n').map_or(0, |at| at + 1);
        if py::lstrip(&text[line_start..m.start()]).starts_with('#') {
            continue;
        }
        let toks = py::split_ws(m.whole());
        let mut package = None;
        let mut features: Vec<String> = Vec::new();
        let list = |value: &str| -> Vec<String> {
            py::strip_chars(value, "\"'")
                .split(',')
                .filter(|f| !f.is_empty())
                .map(str::to_string)
                .collect()
        };
        for (j, tok) in toks.iter().enumerate() {
            let next = toks.get(j + 1);
            if matches!(*tok, "-p" | "--package") && next.is_some() {
                package = next.map(|p| p.to_string());
            } else if *tok == "--features" && next.is_some() {
                features = next.map(|v| list(v)).unwrap_or_default();
            } else if let Some(value) = tok.strip_prefix("--features=") {
                features = list(value);
            }
        }
        out.push((m.start(), package, features));
    }
    out
}

/// Every `--features` set run-ci.sh builds wz-ap-demo with, unioned and sorted.
pub fn ap_demo_lane_features(corpus: &Corpus) -> Result<Vec<String>, String> {
    let text = match corpus.text(RUN_CI) {
        Ok(Some(text)) => py::universal_newlines(text),
        Ok(None) => return Err(format!("{RUN_CI}: no such file")),
        Err(e) => return Err(e.to_string()),
    };
    let mut feats: BTreeSet<String> = BTreeSet::new();
    for (offset, package, build_feats) in cargo_builds(&text) {
        if package.as_deref() != Some("wz-ap-demo") {
            continue;
        }
        let unresolved: Vec<String> = build_feats
            .iter()
            .filter(|f| f.contains('$'))
            .cloned()
            .collect();
        if !unresolved.is_empty() {
            return Err(format!(
                "run-ci.sh offset {} builds wz-ap-demo with a shell-assembled feature list {}; \
                 the lane feature union cannot resolve it",
                text[..offset].chars().count(),
                py_str_list(&unresolved)
            ));
        }
        feats.extend(build_feats);
    }
    Ok(feats.into_iter().collect())
}

/// The closure of a binary a corpus test drives, by the harness helper it calls. The two C ABI
/// libraries are built through the facade's feature, whose closure is theirs.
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

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn feature_closure_reads_two_chained_builds_as_two() {
        let text = concat!(
            "x() {\n    (cd crates \\\n        && car",
            "go build -p demo --quiet --features \\\n            a,b \\\n        && car",
            "go build -p probe --quiet) || return 1\n}\n"
        );
        let builds = cargo_builds(text);
        assert_eq!(builds.len(), 2);
        assert_eq!(builds[0].1.as_deref(), Some("demo"));
        assert_eq!(builds[0].2, strings(&["a", "b"]));
        assert_eq!(builds[1], (builds[1].0, Some("probe".to_string()), vec![]));
        assert_eq!(&text[builds[0].0..builds[0].0 + 11], "cargo build");
    }

    #[test]
    fn feature_closure_skips_a_commented_build_and_reads_the_equals_form() {
        let text = concat!(
            "# car",
            "go build -p nope --features z\ncar",
            "go build -p lib --features=\"wz/x,y\"\ncar",
            "go build --release\n"
        );
        let builds = cargo_builds(text);
        assert_eq!(
            builds,
            vec![
                (35, Some("lib".to_string()), strings(&["wz/x", "y"])),
                (74, None, vec![]),
            ]
        );
    }

    #[test]
    fn feature_closure_refuses_a_shell_assembled_demo_list() {
        let corpus = Corpus::in_memory([(
            RUN_CI,
            concat!(
                "a() {\n    car",
                "go build -p wz-ap-demo --features a,b\n    car",
                "go build -p wz-ap-demo --features \"$feats\"\n}\n"
            ),
        )]);
        let refused = ap_demo_lane_features(&corpus).expect_err("a $ list is refused");
        assert_eq!(
            refused,
            "run-ci.sh offset 55 builds wz-ap-demo with a shell-assembled feature list \
             ['$feats']; the lane feature union cannot resolve it"
        );
        let plain = Corpus::in_memory([(
            RUN_CI,
            concat!(
                "car",
                "go build -p wz-ap-demo --features b,a\ncar",
                "go build -p other --features z\n"
            ),
        )]);
        assert_eq!(ap_demo_lane_features(&plain), Ok(strings(&["a", "b"])));
    }

    #[test]
    fn feature_closure_reads_each_build_of_a_lane() {
        let text = concat!(
            "cd crates && car",
            "go build -p wz-a --features x,y && car",
            "go build -p wz-b\n",
            "  # car",
            "go build -p wz-commented --features z\n",
            "car",
            "go build --release --package wz-c --features \\\n",
            "    \"p,wz/transport-stats\" --bin d\n",
            "car",
            "go build -p wz-d --features=q,,r; echo done\n",
            "cargo build -p\n",
        );
        let builds = cargo_builds(text);
        assert_eq!(
            builds,
            vec![
                (13, Some("wz-a".to_string()), strings(&["x", "y"])),
                (51, Some("wz-b".to_string()), Vec::new()),
                (
                    116,
                    Some("wz-c".to_string()),
                    strings(&["p", "wz/transport-stats"])
                ),
                (201, Some("wz-d".to_string()), strings(&["q", "r"])),
                (248, None, Vec::new()),
            ]
        );
    }

    #[test]
    fn feature_closure_offsets_bytes_and_prints_characters() {
        let text = concat!(
            "# \u{e9}\ncar",
            "go build -p wz-ap-demo --features \"$feats\"\n"
        );
        let builds = cargo_builds(text);
        assert_eq!(builds[0].0, 5);
        assert_eq!(&text[builds[0].0..builds[0].0 + 11], "cargo build");
        let corpus = Corpus::in_memory([(RUN_CI, text)]);
        assert_eq!(
            ap_demo_lane_features(&corpus).expect_err("a shell list"),
            "run-ci.sh offset 4 builds wz-ap-demo with a shell-assembled feature list ['$feats']; \
             the lane feature union cannot resolve it"
        );
    }

    #[test]
    fn feature_closure_unions_the_demo_lanes_and_needs_the_lane_script() {
        let corpus = Corpus::in_memory([(
            RUN_CI,
            concat!(
                "car",
                "go build -p wz-ap-demo --features b,a\r\ncar",
                "go build -p wz-ap-demo --features \
             a,c\r\ncar",
                "go build -p wz-other --features z\r\n"
            ),
        )]);
        assert_eq!(
            ap_demo_lane_features(&corpus),
            Ok(strings(&["a", "b", "c"]))
        );
        let none = Corpus::in_memory([("README.md", "x\n")]);
        assert_eq!(
            ap_demo_lane_features(&none).expect_err("no lane script"),
            "scripts/run-ci.sh: no such file"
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
