// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `doc-feature-sets`: which feature configurations Layers C1bz and C1bzr document a crate under,
//! and which the lanes that build a crate's targets build.
//!
//! `scripts/run-ci.sh`, `scripts/lib/nondefault-tests-gate.sh` and
//! `scripts/lib/nondefault-features-gate.sh` run this gate as `scripts/wz-verify.sh
//! doc_feature_sets`, in place of its script. The script stays for the modules that import it
//! (`reduced_docs_gate`, `reduced_points_gate`), until they are ported.
//!
//! The port of `scripts/lib/doc_feature_sets.py`, whose docstring (printed whole on a usage
//! error, as [`USAGE_DOC`]) states the sets, the guard, the targets and the reduced
//! configurations. It is a planner more than a gate: `run-ci.sh` runs its `--selftest` as a leg
//! and asks it for a crate's configurations, so the registry runs it with `--selftest`.
//!
//! Differences:
//! 1. The sources a crate documents are the corpus's `.rs` files under each documented target's
//!    directory, where the script globs the disk: an ignored or untracked `.rs` file there is
//!    read by the script only. A target whose `src_path` is outside the tree reads nothing.
//! 2. A failing selftest check prints its own line on stderr and exits 1, where the script dies
//!    with an `AssertionError` traceback (exit 1); a passing one prints the same line.
//! 3. A non-string item of an `except`, `refused` or `keeps` list is read as no feature, where
//!    the script would compare it as a value; the manifests are TOML lists of names.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use wz_corpus::py::{py_repr, strip, J};
use wz_corpus::pyre::{self, Re};
use wz_corpus::Corpus;

use crate::gate::{Context, Docstring, Gate, Origin, Reads, Report};
use crate::text::py_str_list;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: true,
    paths: &[],
    env: &[],
    outside: &[],
};

pub const ALL_FEATURES: &str = "--all-features";
pub const NO_DEFAULT_FEATURES: &str = "--no-default-features";
pub const METADATA_KEY: &str = "wz-docs";
const TARGETS_KEY: &str = "clippy-targets";
const KEEPS_KEY: &str = "keeps";
pub const ALL_TARGETS: &str = "--all-targets";
/// The cargo target selectors a set may narrow its targets to.
const TARGET_SELECTORS: [&str; 6] = [
    ALL_TARGETS,
    "--lib",
    "--bins",
    "--tests",
    "--examples",
    "--benches",
];
/// The selectors that build a target in test mode.
const TEST_SELECTORS: [&str; 2] = ["--tests", "--benches"];
/// The cargo targets `cargo doc` documents.
const DOCUMENTED_KINDS: [&str; 7] = [
    "lib",
    "rlib",
    "dylib",
    "cdylib",
    "staticlib",
    "proc-macro",
    "bin",
];

static CFG_FEATURE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#"feature\s*=\s*"([^"]+)""#, pyre::NONE));
static BUILD_SCRIPT_FEATURE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"CARGO_FEATURE_([A-Z0-9_]+)", pyre::NONE));

/// What the script prints on stderr for a usage error: its docstring.
pub const USAGE_DOC: Docstring = r#"R3768 (no register item) -- which feature configurations Layers C1bz and C1bzr document a crate
under. The reduced configurations (C1bzr) are R3802's.

THE PROBLEM. C1bz documents a crate with every feature on, because a module behind a feature that
is off is not compiled and its doc links are never checked. That is right for a crate whose
features are compatible and wrong for one that refuses a combination: `wz` stops, by
`compile_error!`, when the AP runtime meets an MCU platform, when the two RTOS platforms meet, and
when the two C ABIs meet. `--all-features` on it ends at the first refusal, so its four refusals
were carried as a budget of four, a number no edit to a doc could move and that said nothing about
the docs.

THE STRUCTURE. A crate that cannot hold every feature at once says so in its manifest, under
`[package.metadata.wz-docs]`, as a list of sets. A set names the features it gives up (`except`)
and holds every other feature of the crate, with one rule that makes "gives up" mean what it says:
a feature that REACHES a given-up feature through the manifest's own implications is given up
with it. Without the rule a preset that implies a given-up platform would bring the platform back
in through the front. Cargo has no spelling for "every feature but these", so the set is computed
and handed to `--features`.

THE GUARD. A set is a claim about coverage, and an unchecked claim is the failure this lane
exists to prevent. The sets of a crate must together hold every feature the crate has; one that
lies in no set has docs nobody builds, and the script refuses the manifest and names it. The one
legitimate way to lie in no set is to BE the refused combination: an aggregate such as `wz`'s
`domain-api`, which turns on both C ABIs, can be enabled by no build and is documented through its
members. Such a feature is named under `refused`, and the check runs both ways: a feature in no set
and not named is a hole, and one named but held by a set is a stale entry.

A crate with no `[package.metadata.wz-docs]` is documented once, under `--all-features`, which is
what the lane always did.

THE TARGETS. The same sets are the configurations the lanes that build a crate's TARGETS use: Layer
C1bf and pre-push gate 7 clippy each one, the reduced points clippy each one without a feature, and
the test census of `nondefault-tests-gate.sh` lists the tests each one builds. A set builds every
target unless it declares `clippy-targets`, a list of cargo target selectors. That is for a set
whose test targets cannot be built on its own configuration: a dev-dependency follows its own
features and not the crate's, or the tests name the heap the set gives up. The manifest says why
beside the declaration, and the declaration is read here, so every one of those lanes builds the
targets one statement names. The census lists a narrowed set's tests only through the selectors
that build a target in test mode (`--tests`, `--benches`): a set narrowed to its library builds
no test, lists none, and adds nothing to the census.

THE OTHER DIRECTION. Those sets are the LARGEST configurations, and a doc link can only break in a
smaller one: a link from an item that is compiled to an item that is not. `slot_plane`'s docs
linked `slot_group`, which needs `transport-multicast`; the crate root's linked `connect_manager`,
which needs `dial`. Both resolved with every feature on and failed in a build without that one.

The REDUCED configurations find that class by giving up one feature at a time. For every set
above and every feature `g` it holds, the set without `g` (and without what reaches `g`, by the
same rule) is a configuration in which every item whose cfg does not need `g` is still compiled
and every item that needs `g` is gone. A link from the first kind to the second fails there and
nowhere else, whatever else the referring item's cfg asks for, because everything else is on.
That is what makes giving one up the right family rather than turning one on: a build with one
feature over a bare crate does not compile a referrer gated on two.

A configuration matters only through what it changes, so two that compile the same items of the
crate are one. Which items the crate compiles depends on the features its own sources and build
script name (a `feature = "x"` cfg, or the variable cargo gives a build script for a feature),
so a configuration is identified by that set,
and one with the identity of a largest set measures nothing the largest set has not. The scan
over-reads (a name in a comment counts), which costs a build and never a configuration.

A largest set can still hold a feature it cannot stand without. A set that gives up one side of
a selector is the other side: `wz-runtime-coop`'s heap set gives up `session-slot`, so `alloc`
is the one form of the task pool its runtime has, and that set without `alloc` is a runtime with
no task pool, which the crate refuses by `compile_error!`. Such a build documents nothing, and
what giving the feature up compiles is the other set's to measure (the slot set holds `alloc`
and gives it up in a reduction of its own). The set names it under `keeps`, and no reduction of
the set gives up a feature it keeps, nor a feature one it keeps reaches, which would take the
kept one with it. So a set that names what it keeps is asked for no configuration its crate
refuses for the want of it.

What this does not reach, stated: a link into a DEPENDENCY's item that a forwarded feature
(`dep/x`) gates, when the crate names no cfg of its own on that feature. Telling those apart
would make a forwarded feature part of the identity, and measured when this was written that is
1188 configurations across the workspace instead of 525, `wz` alone 587 instead of 25. The links a dependency's own
docs carry are measured in the dependency; the residue is a crate's links INTO it.

Usage:
    doc_feature_sets.py <crate>            one line per largest set: `<label> <cargo argument>...`
    doc_feature_sets.py --reduced <crate>  the same, one line per reduced configuration
    doc_feature_sets.py --clippy <crate>   one line per largest set: `<label>`, the target
                                           selectors it builds, then its cargo arguments
    doc_feature_sets.py --tests <crate>    one line per largest set: `<label>`, then the
                                           `cargo test` arguments that list its tests; the label
                                           alone for a set whose targets build no test
    doc_feature_sets.py --selftest
Exit: 0 sets printed; 1 usage or the workspace could not be read; 2 the manifest is wrong.
"#;

/// A feature map, in the manifest's order: each feature and what it turns on.
type Features = Vec<(String, Vec<String>)>;

/// One configuration: its label and its features.
pub type Set = (String, Vec<String>);
/// A configuration's label and its arguments; none for a set that builds no test.
type Configurations = Vec<(String, Option<Vec<String>>)>;

/// Python's truth of a value read from JSON.
fn truthy(value: Option<&J>) -> bool {
    match value {
        None | Some(J::Null) | Some(J::Bool(false)) | Some(J::Int(0)) => false,
        Some(J::Str(s)) => !s.is_empty(),
        Some(J::List(items)) => !items.is_empty(),
        Some(J::Dict(items)) => !items.is_empty(),
        Some(_) => true,
    }
}

/// `list(value)` of a value that holds names: a list's strings, or a string's characters.
fn names_of(value: Option<&J>) -> Vec<String> {
    match value {
        Some(J::List(items)) => items
            .iter()
            .filter_map(|item| item.as_str().map(str::to_string))
            .collect(),
        Some(J::Str(s)) => s.chars().map(String::from).collect(),
        _ => Vec::new(),
    }
}

fn repr_of(value: Option<&J>) -> String {
    value.map_or_else(|| "None".to_string(), py_repr)
}

fn features_of(package: &J) -> Features {
    match package.get("features") {
        Some(J::Dict(items)) => items
            .iter()
            .map(|(name, implies)| (name.clone(), names_of(Some(implies))))
            .collect(),
        _ => Vec::new(),
    }
}

fn has(features: &Features, name: &str) -> bool {
    features.iter().any(|(n, _)| n == name)
}

/// `name` and every feature of the same crate it turns on, through the manifest.
fn implied_features(features: &Features, name: &str) -> BTreeSet<String> {
    let mut seen = BTreeSet::new();
    let mut stack = vec![name.to_string()];
    while let Some(current) = stack.pop() {
        if !seen.insert(current.clone()) {
            continue;
        }
        if let Some((_, entries)) = features.iter().find(|(n, _)| *n == current) {
            for entry in entries {
                if has(features, entry) {
                    stack.push(entry.clone());
                }
            }
        }
    }
    seen
}

/// Every feature that does not reach one of `except`, in the manifest's order.
fn feature_set(features: &Features, except: &[String]) -> Result<Vec<String>, String> {
    let unknown: Vec<&String> = except.iter().filter(|e| !has(features, e)).collect();
    if !unknown.is_empty() {
        return Err(format!(
            "a set gives up {}, which the crate does not have as a feature",
            py_str_list(&unknown)
        ));
    }
    let given_up: BTreeSet<&String> = except.iter().collect();
    Ok(features
        .iter()
        .map(|(name, _)| name)
        .filter(|name| {
            implied_features(features, name)
                .iter()
                .all(|f| !given_up.contains(f))
        })
        .cloned()
        .collect())
}

/// The target selectors a declared set builds: its `clippy-targets`, or every target.
fn entry_targets(entry: &J) -> Result<Vec<String>, String> {
    let Some(targets) = entry.get(TARGETS_KEY) else {
        return Ok(vec![ALL_TARGETS.to_string()]);
    };
    let good = match targets {
        J::List(items) => {
            let names: Vec<Option<&str>> = items.iter().map(J::as_str).collect();
            let distinct: BTreeSet<String> = items.iter().map(py_repr).collect();
            !items.is_empty()
                && names
                    .iter()
                    .all(|n| n.is_some_and(|n| TARGET_SELECTORS.contains(&n)))
                && distinct.len() == items.len()
                && !(names.contains(&Some(ALL_TARGETS)) && items.len() > 1)
        }
        _ => false,
    };
    if !good {
        return Err(format!(
            "the set {} declares {TARGETS_KEY} {}; want a non-empty list of distinct selectors \
             from {}, {ALL_TARGETS} alone",
            repr_of(entry.get("name")),
            py_repr(targets),
            py_str_list(&TARGET_SELECTORS)
        ));
    }
    Ok(names_of(Some(targets)))
}

/// The features a declared set keeps in every reduction: its `keeps`, or none.
fn entry_keeps(entry: &J, members: &[String]) -> Result<Vec<String>, String> {
    let keeps = entry.get(KEEPS_KEY);
    let good = match keeps {
        None => true,
        Some(J::List(items)) => {
            let distinct: BTreeSet<String> = items.iter().map(py_repr).collect();
            items
                .iter()
                .all(|k| k.as_str().is_some_and(|k| members.iter().any(|m| m == k)))
                && distinct.len() == items.len()
        }
        Some(_) => false,
    };
    if !good {
        let shown = keeps.map_or_else(|| "[]".to_string(), py_repr);
        return Err(format!(
            "the set {} declares {KEEPS_KEY} {shown}; want a list of distinct features the set \
             holds",
            repr_of(entry.get("name"))
        ));
    }
    Ok(names_of(keeps))
}

fn config_of(package: &J) -> Option<&J> {
    match package.get("metadata") {
        Some(metadata) if truthy(Some(metadata)) => match metadata.get(METADATA_KEY) {
            Some(J::Null) | None => None,
            config => config,
        },
        _ => None,
    }
}

fn declared_entries(config: &J) -> Vec<&J> {
    match config.get("feature-sets") {
        Some(J::List(items)) => items.iter().collect(),
        _ => Vec::new(),
    }
}

/// `[(set name, [feature, ...])]` for a package, or none when it documents once.
pub fn documentation_sets(package: &J) -> Result<Vec<Set>, String> {
    let Some(config) = config_of(package) else {
        return Ok(Vec::new());
    };
    let features = features_of(package);
    if !truthy(config.get("feature-sets")) {
        return Err(format!(
            "[package.metadata.{METADATA_KEY}] declares no feature-sets"
        ));
    }
    let mut sets: Vec<Set> = Vec::new();
    let mut names: BTreeSet<String> = BTreeSet::new();
    for entry in declared_entries(config) {
        let name = entry.get("name");
        if !truthy(name) || names.contains(&repr_of(name)) {
            return Err(format!(
                "a feature set is unnamed or named twice: {}",
                repr_of(name)
            ));
        }
        names.insert(repr_of(name));
        entry_targets(entry)?;
        let members = feature_set(&features, &names_of(entry.get("except")))?;
        entry_keeps(entry, &members)?;
        let label = name.and_then(J::as_str).unwrap_or_default().to_string();
        sets.push((label, members));
    }

    let refused = names_of(config.get("refused"));
    let covered: BTreeSet<&String> = sets.iter().flat_map(|(_, members)| members).collect();
    let missing: Vec<&String> = features
        .iter()
        .map(|(name, _)| name)
        .filter(|name| !covered.contains(name))
        .collect();
    let holes: Vec<&String> = missing
        .iter()
        .copied()
        .filter(|name| !refused.contains(name))
        .collect();
    if !holes.is_empty() {
        let more = if holes.len() > 12 { " ..." } else { "" };
        return Err(format!(
            "{} feature(s) lie in no set and are not named in `refused`, so their docs are built \
             by nobody: {}{more}",
            holes.len(),
            py_str_list(&holes[..holes.len().min(12)])
        ));
    }
    let stale: Vec<&String> = refused
        .iter()
        .filter(|name| !missing.contains(name))
        .collect();
    if !stale.is_empty() {
        return Err(format!(
            "`refused` names {}, which a set holds or the crate lacks; drop them",
            py_str_list(&stale)
        ));
    }
    Ok(sets)
}

/// The declared sets, or the one set of every feature when the crate declares none.
fn largest_sets(package: &J) -> Result<Vec<Set>, String> {
    let sets = documentation_sets(package)?;
    if sets.is_empty() {
        let every = features_of(package).into_iter().map(|(n, _)| n).collect();
        return Ok(vec![("all".to_string(), every)]);
    }
    Ok(sets)
}

/// Cargo arguments that enable exactly `members`.
fn features_argument(members: &[String]) -> Vec<String> {
    vec![
        NO_DEFAULT_FEATURES.to_string(),
        format!("--features={}", members.join(",")),
    ]
}

/// `[(label, cargo arguments)]`, one per largest configuration of the crate.
fn cargo_arguments(package: &J) -> Result<Vec<Set>, String> {
    let sets = documentation_sets(package)?;
    if sets.is_empty() {
        return Ok(vec![("all".to_string(), vec![ALL_FEATURES.to_string()])]);
    }
    Ok(sets
        .into_iter()
        .map(|(name, members)| (name, features_argument(&members)))
        .collect())
}

/// `set name -> target selectors` for every largest set of the package.
fn declared_targets(package: &J) -> Result<BTreeMap<String, Vec<String>>, String> {
    if documentation_sets(package)?.is_empty() {
        return Ok(BTreeMap::from([(
            "all".to_string(),
            vec![ALL_TARGETS.to_string()],
        )]));
    }
    let config = config_of(package).expect("a package with sets has a config");
    declared_entries(config)
        .into_iter()
        .map(|entry| {
            let name = entry.get("name").and_then(J::as_str).unwrap_or_default();
            Ok((name.to_string(), entry_targets(entry)?))
        })
        .collect()
}

/// `set name -> features every reduction of it keeps` for every largest set of the package.
fn declared_keeps(package: &J) -> Result<BTreeMap<String, Vec<String>>, String> {
    let sets = documentation_sets(package)?;
    if sets.is_empty() {
        return Ok(BTreeMap::from([("all".to_string(), Vec::new())]));
    }
    let config = config_of(package).expect("a package with sets has a config");
    declared_entries(config)
        .into_iter()
        .zip(&sets)
        .map(|(entry, (name, members))| Ok((name.clone(), entry_keeps(entry, members)?)))
        .collect()
}

/// `[(label, cargo arguments)]` a lane that builds each largest configuration's targets runs.
pub fn clippy_arguments(package: &J) -> Result<Vec<Set>, String> {
    let targets = declared_targets(package)?;
    Ok(cargo_arguments(package)?
        .into_iter()
        .map(|(label, args)| {
            let mut out = targets[&label].clone();
            out.extend(args);
            (label, out)
        })
        .collect())
}

/// The `cargo test` selectors that list the tests a set's `targets` build; none for a set
/// whose targets build no test.
fn test_selectors(targets: &[String]) -> Option<Vec<String>> {
    if targets == [ALL_TARGETS] {
        return Some(Vec::new());
    }
    let selectors: Vec<String> = targets
        .iter()
        .filter(|t| TEST_SELECTORS.contains(&t.as_str()))
        .cloned()
        .collect();
    (!selectors.is_empty()).then_some(selectors)
}

/// `[(label, cargo test arguments)]`, one per largest configuration; none for a set that
/// builds no test.
fn test_arguments(package: &J) -> Result<Configurations, String> {
    let targets = declared_targets(package)?;
    Ok(cargo_arguments(package)?
        .into_iter()
        .map(|(label, args)| {
            let listed = test_selectors(&targets[&label]).map(|mut selectors| {
                selectors.extend(args);
                selectors
            });
            (label, listed)
        })
        .collect())
}

/// The texts of the Rust sources of the targets `cargo doc` documents, and the build script.
fn documented_texts(package: &J, corpus: &Corpus) -> Vec<String> {
    let root = corpus
        .root()
        .map(|root| format!("{}/", root.display()))
        .unwrap_or_default();
    let relative = |path: &str| path.strip_prefix(&root).map(str::to_string);
    let mut files: BTreeSet<String> = BTreeSet::new();
    let targets = match package.get("targets") {
        Some(J::List(targets)) => targets.as_slice(),
        _ => &[],
    };
    for target in targets {
        let kinds = names_of(target.get("kind"));
        let Some(src) = target
            .get("src_path")
            .and_then(J::as_str)
            .and_then(relative)
        else {
            continue;
        };
        if kinds.iter().any(|k| k == "custom-build") {
            files.insert(src);
        } else if kinds.iter().any(|k| DOCUMENTED_KINDS.contains(&k.as_str())) {
            let dir = src.rsplit_once('/').map_or("", |(dir, _)| dir);
            let prefix = if dir.is_empty() {
                String::new()
            } else {
                format!("{dir}/")
            };
            files.extend(
                corpus
                    .files()
                    .iter()
                    .map(|f| f.path())
                    .filter(|p| p.starts_with(&prefix) && p.ends_with(".rs"))
                    .map(str::to_string),
            );
        }
    }
    files
        .iter()
        .filter_map(|path| corpus.text(path).ok().flatten().map(str::to_string))
        .collect()
}

/// The features of `features` that the source `texts` name.
fn named_features(features: &Features, texts: &[&str]) -> BTreeSet<String> {
    let by_env: BTreeMap<String, &String> = features
        .iter()
        .map(|(name, _)| (name.to_uppercase().replace('-', "_"), name))
        .collect();
    let mut named = BTreeSet::new();
    for text in texts {
        named.extend(
            CFG_FEATURE
                .findall(text)
                .into_iter()
                .filter(|n| has(features, n)),
        );
        named.extend(
            BUILD_SCRIPT_FEATURE
                .findall(text)
                .into_iter()
                .filter_map(|n| by_env.get(&n).map(|name| name.to_string())),
        );
    }
    named
}

/// One reduced configuration: its label, its largest set, the features given up, the kept.
type Point = (String, String, Vec<String>, Vec<String>);

/// Every largest set without one feature it holds, one per distinct compiled crate.
fn reduced_points(package: &J, named: &BTreeSet<String>) -> Result<Vec<Point>, String> {
    let features = features_of(package);
    let largest = largest_sets(package)?;
    let keeps = declared_keeps(package)?;
    let identity = |members: &[String]| -> BTreeSet<String> {
        members
            .iter()
            .filter(|m| named.contains(*m))
            .cloned()
            .collect()
    };
    let largest_identities: BTreeSet<BTreeSet<String>> = largest
        .iter()
        .map(|(_, members)| identity(members))
        .collect();
    let mut by_identity: BTreeMap<BTreeSet<String>, usize> = BTreeMap::new();
    let mut reduced: Vec<Point> = Vec::new();
    for (set_name, members) in &largest {
        for given_up in members {
            if !named.contains(given_up) {
                continue;
            }
            let kept: Vec<String> = members
                .iter()
                .filter(|f| !implied_features(&features, f).contains(given_up))
                .cloned()
                .collect();
            let set_keeps = keeps.get(set_name).cloned().unwrap_or_default();
            if !set_keeps.iter().all(|k| kept.contains(k)) {
                continue;
            }
            let key = identity(&kept);
            if largest_identities.contains(&key) {
                continue;
            }
            if let Some(&at) = by_identity.get(&key) {
                let aliases = &mut reduced[at].2;
                if !aliases.contains(given_up) {
                    aliases.push(given_up.clone());
                }
                continue;
            }
            by_identity.insert(key, reduced.len());
            reduced.push((
                format!("{set_name}-without-{given_up}"),
                set_name.clone(),
                vec![given_up.clone()],
                kept,
            ));
        }
    }
    Ok(reduced)
}

/// `reduced_points` without the provenance.
fn reduced_sets(package: &J, named: &BTreeSet<String>) -> Result<Vec<Set>, String> {
    Ok(reduced_points(package, named)?
        .into_iter()
        .map(|(label, _, _, kept)| (label, kept))
        .collect())
}

/// `[(label, cargo arguments)]`, one per reduced configuration of the crate.
fn reduced_arguments(package: &J, corpus: &Corpus) -> Result<Vec<Set>, String> {
    let texts = documented_texts(package, corpus);
    let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
    let named = named_features(&features_of(package), &texts);
    Ok(reduced_sets(package, &named)?
        .into_iter()
        .map(|(name, kept)| (name, features_argument(&kept)))
        .collect())
}

/// The workspace member `crate_name`, as `cargo metadata` describes it; the error is the run's
/// own report.
fn workspace_package(corpus: &Corpus, crate_name: &str) -> Result<J, Report> {
    let run = corpus
        .cargo_metadata("crates", &["--no-deps", "--format-version", "1"])
        .map_err(|e| Report::refused(format!("doc-feature-sets: cargo metadata failed: {e}")))?;
    if run.code != Some(0) {
        return Err(Report::refused(format!(
            "doc-feature-sets: cargo metadata failed: {}",
            strip(&run.stderr)
        )));
    }
    let metadata = run
        .json()
        .map_err(|e| Report::refused(format!("doc-feature-sets: cargo metadata failed: {e}")))?;
    let metadata = J::from_serde(metadata);
    if let Some(J::List(packages)) = metadata.get("packages") {
        if let Some(package) = packages
            .iter()
            .find(|p| p.get("name").and_then(J::as_str) == Some(crate_name))
        {
            return Ok(package.clone());
        }
    }
    Err(Report::refused(format!(
        "doc-feature-sets: {crate_name} is not a workspace member"
    )))
}

/// The modes the script answers for a crate.
#[derive(Clone, Copy)]
enum Mode {
    Largest,
    Reduced,
    Clippy,
    Tests,
}

fn configurations(mode: Mode, package: &J, corpus: &Corpus) -> Result<Configurations, String> {
    let some = |sets: Vec<Set>| -> Configurations {
        sets.into_iter().map(|(l, a)| (l, Some(a))).collect()
    };
    Ok(match mode {
        Mode::Largest => some(cargo_arguments(package)?),
        Mode::Reduced => some(reduced_arguments(package, corpus)?),
        Mode::Clippy => some(clippy_arguments(package)?),
        Mode::Tests => test_arguments(package)?,
    })
}

// ---- the selftest ----------------------------------------------------------------------------

fn s(text: &str) -> J {
    J::s(text)
}

fn list(items: &[&str]) -> J {
    J::strs(items.iter().copied())
}

fn dict(items: Vec<(&str, J)>) -> J {
    J::Dict(items.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

fn set_of(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| s.to_string()).collect()
}

/// A failed check: the line the selftest prints for it.
macro_rules! ensure {
    ($cond:expr, $($what:tt)+) => {
        if !$cond {
            return Err(format!($($what)+));
        }
    };
}

fn selftest_features() -> J {
    dict(vec![
        ("default", list(&[])),
        ("tokio", list(&["dep:tokio"])),
        ("mcu-a", list(&[])),
        ("mcu-b", list(&[])),
        ("ap-preset", list(&["tokio", "extra"])),
        ("mcu-preset", list(&["mcu-a"])),
        ("mixed-preset", list(&["tokio", "mcu-a"])),
        ("extra", list(&["dep:x", "x/feat"])),
    ])
}

fn package_of(features: J, sets: J, extra: Vec<(&str, J)>) -> J {
    let mut config = vec![("feature-sets", sets)];
    config.extend(extra);
    dict(vec![
        ("features", features),
        ("metadata", dict(vec![(METADATA_KEY, dict(config))])),
    ])
}

fn named_set(name: &str, except: &[&str]) -> J {
    dict(vec![("name", s(name)), ("except", list(except))])
}

/// The sets of one crate, the implication rule, `refused` both ways and the arguments.
fn selftest_sets() -> Result<(), String> {
    let features = features_of(&dict(vec![("features", selftest_features())]));
    let ap = feature_set(&features, &strings(&["mcu-a", "mcu-b"]))?;
    let holds = |set: &[String], name: &str| set.iter().any(|f| f == name);
    ensure!(
        holds(&ap, "tokio") && holds(&ap, "ap-preset") && holds(&ap, "extra"),
        "the ap set lacks a feature it holds: {ap:?}"
    );
    ensure!(
        !holds(&ap, "mcu-a") && !holds(&ap, "mixed-preset") && !holds(&ap, "mcu-preset"),
        "the ap set holds a feature it gives up: {ap:?}"
    );
    let mcu = feature_set(&features, &strings(&["tokio"]))?;
    ensure!(
        holds(&mcu, "mcu-preset") && holds(&mcu, "mcu-a") && holds(&mcu, "mcu-b"),
        "the mcu set lacks a feature it holds: {mcu:?}"
    );
    ensure!(
        !holds(&mcu, "ap-preset") && !holds(&mcu, "mixed-preset") && !holds(&mcu, "tokio"),
        "the mcu set holds a feature it gives up: {mcu:?}"
    );
    ensure!(
        implied_features(&features, "extra") == set_of(&["extra"]),
        "an entry that reaches into a dependency implied a feature of this crate"
    );

    let sets = J::List(vec![
        named_set("ap", &["mcu-a", "mcu-b"]),
        named_set("mcu", &["tokio"]),
    ]);
    let package = package_of(selftest_features(), sets.clone(), vec![]);
    match documentation_sets(&package) {
        Err(error) => ensure!(error.contains("mixed-preset"), "{error}"),
        Ok(_) => return Err("a feature in no set was accepted".to_string()),
    }
    let refused = |names: &[&str]| {
        package_of(
            selftest_features(),
            sets.clone(),
            vec![("refused", list(names))],
        )
    };
    let accepted = documentation_sets(&refused(&["mixed-preset"]))?;
    let labels: Vec<&str> = accepted.iter().map(|(n, _)| n.as_str()).collect();
    ensure!(labels == ["ap", "mcu"], "{accepted:?}");
    match documentation_sets(&refused(&["mixed-preset", "extra"])) {
        Err(error) => ensure!(error.contains("extra"), "{error}"),
        Ok(_) => return Err("a stale refused entry was accepted".to_string()),
    }
    let arguments = cargo_arguments(&refused(&["mixed-preset"]))?;
    let labels: Vec<&str> = arguments.iter().map(|(n, _)| n.as_str()).collect();
    ensure!(labels == ["ap", "mcu"], "{arguments:?}");
    ensure!(
        arguments
            .iter()
            .all(|(_, args)| args[0] == NO_DEFAULT_FEATURES && args[1].starts_with("--features=")),
        "{arguments:?}"
    );

    let bare = dict(vec![("features", selftest_features())]);
    ensure!(
        cargo_arguments(&bare)? == vec![("all".to_string(), strings(&[ALL_FEATURES]))],
        "a crate with no sets is not one build with every feature"
    );
    ensure!(
        clippy_arguments(&bare)?
            == vec![("all".to_string(), strings(&[ALL_TARGETS, ALL_FEATURES]))],
        "a crate with no sets does not build every target"
    );
    ensure!(
        test_arguments(&bare)? == vec![("all".to_string(), Some(strings(&[ALL_FEATURES])))],
        "a crate with no sets does not list its tests with cargo test's own targets"
    );
    Ok(())
}

fn targeted(lean: J) -> J {
    package_of(
        dict(vec![
            ("alloc", list(&[])),
            ("slot", list(&[])),
            ("tls", list(&[])),
        ]),
        J::List(vec![
            named_set("heap", &["slot"]),
            dict(vec![
                ("name", s("lean")),
                ("except", list(&["alloc"])),
                (TARGETS_KEY, lean),
            ]),
        ]),
        vec![],
    )
}

/// The target selectors a set declares, and the readers that refuse a bad declaration.
fn selftest_targets() -> Result<(), String> {
    let heap_features = strings(&[NO_DEFAULT_FEATURES, "--features=alloc,tls"]);
    let lean_features = strings(&[NO_DEFAULT_FEATURES, "--features=slot,tls"]);
    let with = |head: &[&str], tail: &[String]| {
        let mut out = strings(head);
        out.extend(tail.iter().cloned());
        out
    };
    let lib_only = targeted(list(&["--lib"]));
    ensure!(
        declared_targets(&lib_only)?
            == BTreeMap::from([
                ("heap".to_string(), strings(&[ALL_TARGETS])),
                ("lean".to_string(), strings(&["--lib"])),
            ]),
        "the declared targets of a set narrowed to its library"
    );
    let clippy = clippy_arguments(&lib_only)?;
    ensure!(
        clippy
            == vec![
                ("heap".to_string(), with(&[ALL_TARGETS], &heap_features)),
                ("lean".to_string(), with(&["--lib"], &lean_features)),
            ],
        "{clippy:?}"
    );
    let tests = test_arguments(&lib_only)?;
    ensure!(
        tests
            == vec![
                ("heap".to_string(), Some(heap_features.clone())),
                ("lean".to_string(), None),
            ],
        "{tests:?}"
    );
    let with_tests = test_arguments(&targeted(list(&["--lib", "--tests"])))?;
    ensure!(
        with_tests[1] == ("lean".to_string(), Some(with(&["--tests"], &lean_features))),
        "{with_tests:?}"
    );
    ensure!(
        test_arguments(&targeted(list(&["--bins", "--examples"])))?[1]
            == ("lean".to_string(), None),
        "a set narrowed to bins and examples lists a test"
    );
    ensure!(
        test_arguments(&targeted(list(&[ALL_TARGETS])))?[1]
            == ("lean".to_string(), Some(lean_features.clone())),
        "a set of every target does not list with cargo test's own"
    );
    let bads = [
        list(&[]),
        list(&["--lob"]),
        list(&["--lib", "--lib"]),
        list(&[ALL_TARGETS, "--lib"]),
        s("--lib"),
    ];
    for bad in bads {
        let package = targeted(bad.clone());
        let refusals = [
            ("documentation_sets", documentation_sets(&package).err()),
            ("clippy_arguments", clippy_arguments(&package).err()),
            ("test_arguments", test_arguments(&package).err()),
        ];
        for (reader, refusal) in refusals {
            match refusal {
                Some(error) => ensure!(
                    error.contains("'lean'") && error.contains(TARGETS_KEY),
                    "{error}"
                ),
                None => return Err(format!("{reader} accepted {TARGETS_KEY} {}", py_repr(&bad))),
            }
        }
    }
    Ok(())
}

/// The reduced configurations: giving up one feature, the duplicates, and `keeps`.
fn selftest_reduced() -> Result<(), String> {
    let reduce = dict(vec![
        ("default", list(&["slot"])),
        ("slot", list(&[])),
        ("group", list(&["slot"])),
        ("preset", list(&["group"])),
        ("forward", list(&["dep:x", "x/feat"])),
    ]);
    let lone = dict(vec![("features", reduce)]);
    let features = features_of(&lone);
    let texts = [
        r#"#[cfg(feature = "slot")] mod a;"#,
        r#"#[cfg(all(feature = "group", not(feature = "nope")))] mod b;"#,
    ];
    let named = named_features(&features, &texts);
    ensure!(named == set_of(&["slot", "group"]), "{named:?}");
    ensure!(
        named_features(&features, &[r#"env::var("CARGO_FEATURE_FORWARD")"#])
            == set_of(&["forward"]),
        "a build script's variable does not name the feature it spells"
    );
    let sets = reduced_sets(&lone, &named)?;
    let labels: Vec<&str> = sets.iter().map(|(l, _)| l.as_str()).collect();
    ensure!(
        labels == ["all-without-slot", "all-without-group"],
        "{sets:?}"
    );
    let of = |label: &str| {
        sets.iter()
            .find(|(l, _)| l == label)
            .map(|(_, kept)| kept.clone())
            .unwrap_or_default()
    };
    let without_slot = of("all-without-slot");
    ensure!(without_slot == strings(&["forward"]), "{without_slot:?}");
    ensure!(
        features_argument(&without_slot) == strings(&[NO_DEFAULT_FEATURES, "--features=forward"]),
        "cargo is not told that default is given up"
    );
    ensure!(
        of("all-without-group") == strings(&["default", "slot", "forward"]),
        "{sets:?}"
    );
    ensure!(
        reduced_sets(&lone, &BTreeSet::new())?.is_empty(),
        "a crate that names no feature has a reduction"
    );

    let twin = package_of(
        dict(vec![("a", list(&[])), ("b", list(&[])), ("c", list(&[]))]),
        J::List(vec![named_set("no-a", &["a"]), named_set("no-b", &["b"])]),
        vec![],
    );
    let labels_of = |named: &[&str]| -> Result<Vec<String>, String> {
        Ok(reduced_sets(&twin, &set_of(named))?
            .into_iter()
            .map(|(l, _)| l)
            .collect())
    };
    let labels = labels_of(&["a", "b", "c"])?;
    ensure!(
        labels == ["no-a-without-b", "no-a-without-c", "no-b-without-c"],
        "{labels:?}"
    );
    let points = reduced_points(&twin, &set_of(&["a", "b", "c"]))?;
    let provenance: Vec<(String, Vec<String>)> = points
        .iter()
        .map(|(_, set_name, given, _)| (set_name.clone(), given.clone()))
        .collect();
    ensure!(
        provenance
            == vec![
                ("no-a".to_string(), strings(&["b", "a"])),
                ("no-a".to_string(), strings(&["c"])),
                ("no-b".to_string(), strings(&["c"])),
            ],
        "{points:?}"
    );
    let labels = labels_of(&["a", "b"])?;
    ensure!(labels == ["no-a-without-b"], "{labels:?}");
    let labels = labels_of(&["a"])?;
    ensure!(labels.is_empty(), "{labels:?}");

    let selector = |keeps: J| {
        package_of(
            dict(vec![
                ("runtime", list(&[])),
                ("alloc", list(&["runtime"])),
                ("slot", list(&["runtime"])),
                ("tls", list(&[])),
            ]),
            J::List(vec![
                dict(vec![
                    ("name", s("heap")),
                    ("except", list(&["slot"])),
                    (KEEPS_KEY, keeps),
                ]),
                named_set("slot", &[]),
            ]),
            vec![],
        )
    };
    let every = set_of(&["runtime", "alloc", "slot", "tls"]);
    let kept_labels: Vec<String> = reduced_sets(&selector(list(&["alloc"])), &every)?
        .into_iter()
        .map(|(l, _)| l)
        .collect();
    ensure!(
        kept_labels
            == [
                "heap-without-tls",
                "slot-without-runtime",
                "slot-without-alloc",
                "slot-without-tls",
            ],
        "{kept_labels:?}"
    );
    ensure!(
        declared_keeps(&selector(list(&["alloc"])))?
            == BTreeMap::from([
                ("heap".to_string(), strings(&["alloc"])),
                ("slot".to_string(), Vec::new()),
            ]),
        "the declared keeps of the heap set"
    );
    ensure!(
        declared_keeps(&dict(vec![("features", selftest_features())]))?
            == BTreeMap::from([("all".to_string(), Vec::new())]),
        "a crate with no sets keeps something"
    );
    let free_labels: Vec<String> = reduced_sets(&selector(list(&[])), &every)?
        .into_iter()
        .map(|(l, _)| l)
        .collect();
    ensure!(
        free_labels.len() >= 2
            && free_labels[..2] == ["heap-without-runtime", "heap-without-alloc"],
        "{free_labels:?}"
    );
    for bad in [
        list(&["slot"]),
        list(&["nope"]),
        list(&["alloc", "alloc"]),
        s("alloc"),
    ] {
        match documentation_sets(&selector(bad.clone())) {
            Err(error) => ensure!(
                error.contains("'heap'") && error.contains(KEEPS_KEY),
                "{error}"
            ),
            Ok(_) => return Err(format!("accepted {KEEPS_KEY} {}", py_repr(&bad))),
        }
    }

    let broken_sets = [
        J::List(vec![named_set("x", &["nope"])]),
        J::List(vec![dict(vec![("except", list(&[]))])]),
        J::List(vec![
            dict(vec![("name", s("x"))]),
            dict(vec![("name", s("x"))]),
        ]),
        J::List(vec![]),
    ];
    for bad in broken_sets {
        let broken = package_of(selftest_features(), bad.clone(), vec![]);
        ensure!(
            documentation_sets(&broken).is_err(),
            "accepted {}",
            py_repr(&bad)
        );
    }
    Ok(())
}

fn selftest() -> Report {
    let mut report = Report::default();
    let parts: [fn() -> Result<(), String>; 3] =
        [selftest_sets, selftest_targets, selftest_reduced];
    for part in parts {
        if let Err(failure) = part() {
            report.code = 1;
            report.err(format!("doc-feature-sets selftest: FAIL -- {failure}"));
            return report;
        }
    }
    report.out("doc-feature-sets selftest: OK");
    report
}

/// The gate.
pub struct DocFeatureSets;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &DocFeatureSets;

impl Gate for DocFeatureSets {
    fn origin(&self) -> Origin {
        Origin::Script("scripts/lib/doc_feature_sets.py")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    /// The test sets and the largest set of a crate the lanes plan.
    #[cfg(test)]
    fn lane_forms(&self) -> &'static [&'static [&'static str]] {
        &[&["--tests", "wz-session-core"], &["wz-session-core"]]
    }

    /// The leg `run-ci.sh` runs with no crate to name.
    fn check_args(&self) -> &'static [&'static str] {
        &["--selftest"]
    }

    /// With no crate named, the script has nothing to plan; its lane leg is the selftest.
    fn check(&self, cx: &Context) -> Report {
        self.selftest(cx)
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    /// The script's own argv: `--selftest` alone, or an optional mode and one crate.
    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        if argv == ["--selftest"] {
            return self.selftest(cx);
        }
        let (mode, rest) = match argv.first().map(String::as_str) {
            Some("--reduced") => (Mode::Reduced, &argv[1..]),
            Some("--clippy") => (Mode::Clippy, &argv[1..]),
            Some("--tests") => (Mode::Tests, &argv[1..]),
            _ => (Mode::Largest, argv),
        };
        if rest.len() != 1 || rest[0].starts_with('-') {
            return Report::refused(USAGE_DOC);
        }
        let crate_name = &rest[0];
        let corpus = match cx.corpus() {
            Ok(corpus) => corpus,
            Err(e) => return Report::refused(format!("doc-feature-sets: {e}")),
        };
        let package = match workspace_package(corpus, crate_name) {
            Ok(package) => package,
            Err(report) => return report,
        };
        match configurations(mode, &package, corpus) {
            Ok(lines) => {
                let mut report = Report::default();
                for (label, arguments) in lines {
                    let mut words = vec![label];
                    words.extend(arguments.unwrap_or_default());
                    report.out(words.join(" "));
                }
                report
            }
            Err(error) => {
                let mut report =
                    Report::refused(format!("doc-feature-sets: {crate_name}: {error}"));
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
        assert_eq!(super::GATE.name(), "doc_feature_sets");
    }

    #[test]
    fn doc_feature_sets_sets_refusals_and_arguments_hold() {
        assert_eq!(selftest_sets(), Ok(()));
    }

    #[test]
    fn doc_feature_sets_target_selectors_hold() {
        assert_eq!(selftest_targets(), Ok(()));
    }

    #[test]
    fn doc_feature_sets_reduced_configurations_hold() {
        assert_eq!(selftest_reduced(), Ok(()));
    }

    #[test]
    fn doc_feature_sets_selftest_prints_ok() {
        let report = selftest();
        assert_eq!(
            (report.code, report.stdout.as_str()),
            (0, "doc-feature-sets selftest: OK\n")
        );
    }

    #[test]
    fn doc_feature_sets_names_its_refusals_as_python_repr_does() {
        let error = documentation_sets(&targeted(s("--lib"))).unwrap_err();
        assert_eq!(
            error,
            "the set 'lean' declares clippy-targets '--lib'; want a non-empty list of distinct \
             selectors from ['--all-targets', '--lib', '--bins', '--tests', '--examples', \
             '--benches'], --all-targets alone"
        );
        let unnamed = package_of(
            selftest_features(),
            J::List(vec![dict(vec![("except", list(&[]))])]),
            vec![],
        );
        assert_eq!(
            documentation_sets(&unnamed).unwrap_err(),
            "a feature set is unnamed or named twice: None"
        );
    }

    #[test]
    fn doc_feature_sets_reads_the_features_a_crate_documents_from_the_corpus() {
        let corpus = Corpus::in_memory([
            ("crates/c/src/lib.rs", "#[cfg(feature = \"slot\")] mod a;\n"),
            (
                "crates/c/src/a.rs",
                "#[cfg(feature = \"group\")] fn f() {}\n",
            ),
            (
                "crates/c/build.rs",
                "fn main() { env::var(\"CARGO_FEATURE_TLS\"); }\n",
            ),
            (
                "crates/d/src/lib.rs",
                "#[cfg(feature = \"forward\")] mod b;\n",
            ),
        ]);
        let package = dict(vec![
            (
                "features",
                dict(vec![
                    ("slot", list(&[])),
                    ("group", list(&[])),
                    ("tls", list(&[])),
                    ("forward", list(&[])),
                ]),
            ),
            (
                "targets",
                J::List(vec![
                    dict(vec![
                        ("kind", list(&["lib"])),
                        ("src_path", s("crates/c/src/lib.rs")),
                    ]),
                    dict(vec![
                        ("kind", list(&["custom-build"])),
                        ("src_path", s("crates/c/build.rs")),
                    ]),
                ]),
            ),
        ]);
        let texts = documented_texts(&package, &corpus);
        let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
        assert_eq!(
            named_features(&features_of(&package), &texts),
            set_of(&["slot", "group", "tls"])
        );
    }
}
