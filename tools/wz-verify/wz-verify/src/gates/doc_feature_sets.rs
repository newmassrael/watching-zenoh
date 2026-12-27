// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `doc-feature-sets`: which feature configurations Layers C1bz and C1bzr document a crate under,
//! and which the lanes that build a crate's targets build.
//!
//! `scripts/run-ci.sh` and `scripts/lib/nondefault-tests-census.sh` run this gate as
//! `scripts/wz-verify.sh doc_feature_sets`, in place of its script. The script stays for the modules that import it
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

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::LazyLock;

use wz_corpus::py::{
    basename, dirname, is_space, join, lstrip, normpath, py_repr, py_repr_str, strip, J,
};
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
the census `nondefault-tests-census.sh` lists the tests each one builds. A set builds every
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

The rest of what a crate refuses it states in its sources, as a guard: a `compile_error!` under a
`cfg` (`#[cfg(all(feature = "a", not(feature = "b")))] compile_error!(..)`), its own or one of a
workspace crate its build reaches. Giving up `g` can leave a feature a guard refuses without `g`:
`wz-capi-c`'s TLS links reach `tls-material-at-link` and `tls-empty-roots-refused`, so giving
up the first takes the links with it, and its guard then refuses the second with no link to
read it; giving up the feature that hands a dependency its lock leaves the dependency's features
that take the lock. Such a configuration is no build and its docs are never read, so a reduction
reads the guards and gives up, with `g`, the least that leaves none of them firing. For a guard
that fires, the features it names that are on are switched off, a feature of the set's crate by
giving it up and a dependency's by giving up every feature of the set that turns it on (through
the manifests, the dependencies' declarations and their default features); of the ways that stop
the guard, the one that gives up the fewest features is taken, then the one first in the
manifest's order, and the next guard is read on what is left. A reduction that no way rescues,
or that only giving up a feature the set keeps does, is no build and is not listed. So the
guards are the crate's own statement of what it refuses, read where they are written, and no
list beside them repeats them.

A guard is read without a target: one that names one (`unix`, `target_os = ".."`, a `cfg` the
build sets) fires only where its features alone decide that it fires, since the configurations
are the same on every host that plans them; and a dependency declared for a target is followed
whatever the target, as a host build takes them all.

What this does not reach, stated: a guard a macro expands, or one in a build dependency, is not
read, and a configuration it refuses is reported refused by the lanes that build it. And a link
into a DEPENDENCY's item that a forwarded feature
(`dep/x`) gates, when the crate names no cfg of its own on that feature. Telling those apart
would make a forwarded feature part of the identity, and measured when this was written that is
1188 configurations across the workspace instead of 525, `wz` alone 587 instead of 25. The links a dependency's own
docs carry are measured in the dependency; the residue is a crate's links INTO it.

Usage:
    doc_feature_sets.py <crate>            one line per largest set: `<label> <cargo argument>...`
    doc_feature_sets.py --reduced <crate>  the same, one line per reduced configuration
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
                    .files_in(&[format!("{prefix}**/*.rs")])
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

// ---- the guards ------------------------------------------------------------------------------

/// A `cfg` predicate as the script reads it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Predicate {
    /// `feature = "name"`.
    Feature(String),
    /// Every other option, as written: a target, or a `cfg` the build sets.
    Other(String),
    All(Vec<Predicate>),
    Any(Vec<Predicate>),
    Not(Box<Predicate>),
}

/// The spellings of the macro a guard's `cfg` gates.
const GUARD_CALLS: [&str; 5] = [
    "compile_error!",
    "::core::compile_error!",
    "core::compile_error!",
    "::std::compile_error!",
    "std::compile_error!",
];
/// The most features of one guard whose every combination is tried; a guard naming more is
/// stopped by switching all of them off.
const GUARD_FEATURES_TRIED: usize = 10;
/// The cargo targets a dependency's build compiles.
const LIBRARY_KINDS: [&str; 6] = ["lib", "rlib", "dylib", "cdylib", "staticlib", "proc-macro"];

fn unreadable(text: &str) -> String {
    format!("cannot read the cfg {}", py_repr_str(strip(text)))
}

/// One token of a `cfg`: a word, a string literal's content, or one of `(),=`.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Token {
    Word(String),
    Text(String),
    Punct(char),
}

/// `text` without its line comments.
fn without_line_comments(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("//") {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        rest = match rest.find('\n') {
            Some(newline) => &rest[newline..],
            None => "",
        };
    }
    out.push_str(rest);
    out
}

fn is_word_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn tokens_of(text: &str, source: &str) -> Result<Vec<Token>, String> {
    let mut tokens = Vec::new();
    let mut rest = source;
    while !rest.is_empty() {
        rest = rest.trim_start_matches(is_space);
        let Some(first) = rest.chars().next() else {
            return Err(unreadable(text));
        };
        if is_word_start(first) {
            let end = rest.find(|c: char| !is_word(c)).unwrap_or(rest.len());
            tokens.push(Token::Word(rest[..end].to_string()));
            rest = &rest[end..];
        } else if first == '"' {
            let bytes = rest.as_bytes();
            let mut at = 1;
            while at < bytes.len() && bytes[at] != b'"' {
                at += if bytes[at] == b'\\' { 2 } else { 1 };
            }
            if at >= bytes.len() {
                return Err(unreadable(text));
            }
            tokens.push(Token::Text(rest[1..at].to_string()));
            rest = &rest[at + 1..];
        } else if "(),=".contains(first) {
            tokens.push(Token::Punct(first));
            rest = &rest[1..];
        } else {
            return Err(unreadable(text));
        }
    }
    Ok(tokens)
}

/// A `cfg` predicate as a tree; the error names the text it could not read.
fn parse_cfg(text: &str) -> Result<Predicate, String> {
    let source = without_line_comments(text);
    let tokens = tokens_of(text, strip(&source))?;
    fn take(tokens: &[Token], at: usize, text: &str) -> Result<(Predicate, usize), String> {
        let Some(Token::Word(value)) = tokens.get(at) else {
            return Err(unreadable(text));
        };
        match tokens.get(at + 1) {
            Some(Token::Punct('(')) => {
                let mut args = Vec::new();
                let mut at = at + 2;
                while tokens.get(at) != Some(&Token::Punct(')')) {
                    let (arg, next) = take(tokens, at, text)?;
                    args.push(arg);
                    at = next;
                    match tokens.get(at) {
                        Some(Token::Punct(',')) => at += 1,
                        Some(Token::Punct(')')) => {}
                        _ => return Err(unreadable(text)),
                    }
                }
                match value.as_str() {
                    "all" => Ok((Predicate::All(args), at + 1)),
                    "any" => Ok((Predicate::Any(args), at + 1)),
                    "not" if args.len() == 1 => {
                        let arg = args.pop().expect("one argument");
                        Ok((Predicate::Not(Box::new(arg)), at + 1))
                    }
                    _ => Err(unreadable(text)),
                }
            }
            Some(Token::Punct('=')) => match tokens.get(at + 2) {
                Some(Token::Text(literal)) if value == "feature" => {
                    Ok((Predicate::Feature(literal.clone()), at + 3))
                }
                Some(Token::Text(literal)) => {
                    Ok((Predicate::Other(format!("{value} = \"{literal}\"")), at + 3))
                }
                _ => Err(unreadable(text)),
            },
            _ => Ok((Predicate::Other(value.clone()), at + 1)),
        }
    }
    let (predicate, end) = take(&tokens, 0, text)?;
    if end != tokens.len() {
        return Err(unreadable(text));
    }
    Ok(predicate)
}

/// Whether `predicate` holds where the features `on` are: `None` where an option that is no
/// feature decides it, which a build that names no target cannot tell.
fn evaluate(predicate: &Predicate, on: &BTreeSet<String>) -> Option<bool> {
    match predicate {
        Predicate::Feature(name) => Some(on.contains(name)),
        Predicate::Other(_) => None,
        Predicate::Not(arg) => evaluate(arg, on).map(|v| !v),
        Predicate::All(args) => {
            let values: Vec<Option<bool>> = args.iter().map(|a| evaluate(a, on)).collect();
            if values.contains(&Some(false)) {
                Some(false)
            } else if values.contains(&None) {
                None
            } else {
                Some(true)
            }
        }
        Predicate::Any(args) => {
            let values: Vec<Option<bool>> = args.iter().map(|a| evaluate(a, on)).collect();
            if values.contains(&Some(true)) {
                Some(true)
            } else if values.contains(&None) {
                None
            } else {
                Some(false)
            }
        }
    }
}

/// Every feature `predicate` names.
fn predicate_features(predicate: &Predicate) -> BTreeSet<String> {
    match predicate {
        Predicate::Feature(name) => BTreeSet::from([name.clone()]),
        Predicate::Other(_) => BTreeSet::new(),
        Predicate::Not(arg) => predicate_features(arg),
        Predicate::All(args) | Predicate::Any(args) => {
            args.iter().flat_map(predicate_features).collect()
        }
    }
}

/// Where the parenthesis at `opening` closes, past the string literals between.
fn closing_parenthesis(text: &str, opening: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut depth = 0usize;
    let mut at = opening;
    while at < bytes.len() {
        match bytes[at] {
            b'"' => {
                at += 1;
                while at < bytes.len() && bytes[at] != b'"' {
                    at += if bytes[at] == b'\\' { 2 } else { 1 };
                }
            }
            b'(' => depth += 1,
            b')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(at);
                }
            }
            _ => {}
        }
        at += 1;
    }
    None
}

/// Where each line of `text` starts, past its blanks and tabs.
fn line_starts(text: &str) -> Vec<usize> {
    let mut starts = vec![0];
    starts.extend(text.match_indices('\n').map(|(at, _)| at + 1));
    starts
}

fn past_blanks(text: &str, mut at: usize) -> usize {
    let bytes = text.as_bytes();
    while at < bytes.len() && (bytes[at] == b' ' || bytes[at] == b'\t') {
        at += 1;
    }
    at
}

/// The `cfg` of every guard `text` holds: a `#[cfg(..)]` that starts its line and whose item
/// is `compile_error!`, with only blanks and line comments between.
fn guards(text: &str) -> Result<Vec<Predicate>, String> {
    let mut found = Vec::new();
    for start in line_starts(text) {
        let at = past_blanks(text, start);
        if !text[at..].starts_with("#[cfg(") {
            continue;
        }
        let opening = at + "#[cfg".len();
        let Some(closing) = closing_parenthesis(text, opening) else {
            continue;
        };
        if text.as_bytes().get(closing + 1) != Some(&b']') {
            continue;
        }
        let mut after = closing + 2;
        loop {
            let stripped = text.len() - lstrip(&text[after..]).len();
            if text[stripped..].starts_with("//") {
                after = text[stripped..]
                    .find('\n')
                    .map_or(text.len(), |newline| stripped + newline);
                continue;
            }
            after = stripped;
            break;
        }
        if GUARD_CALLS
            .iter()
            .any(|call| text[after..].starts_with(call))
        {
            found.push(parse_cfg(&text[opening + 1..closing])?);
        }
    }
    Ok(found)
}

/// Where the attribute that opens at `start` (its `#`) ends, past its `]`.
fn attribute_end(text: &str, start: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut depth = 0usize;
    let mut at = start + 1;
    while at < bytes.len() {
        match bytes[at] {
            b'"' => {
                at += 1;
                while at < bytes.len() && bytes[at] != b'"' {
                    at += if bytes[at] == b'\\' { 2 } else { 1 };
                }
            }
            b'(' | b'[' => depth += 1,
            close @ (b')' | b']') => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return (close == b']').then_some(at + 1);
                }
            }
            _ => {}
        }
        at += 1;
    }
    None
}

/// `{where an outer attribute ends: (where it starts, what its brackets hold)}`.
fn attribute_spans(text: &str) -> BTreeMap<usize, (usize, String)> {
    let mut spans = BTreeMap::new();
    for (start, _) in text.match_indices("#[") {
        if let Some(end) = attribute_end(text, start) {
            spans.insert(end, (start, text[start + 2..end - 1].to_string()));
        }
    }
    spans
}

/// What the brackets of each attribute of the item at `at` hold, nearest first: the
/// attributes directly above it, comments and blanks between.
fn attributes_above(
    text: &str,
    spans: &BTreeMap<usize, (usize, String)>,
    at: usize,
) -> Vec<String> {
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    let mut at = at;
    loop {
        let mut end = at;
        while end > 0 && matches!(bytes[end - 1], b' ' | b'\t' | b'\r' | b'\n') {
            end -= 1;
        }
        let line_start = text[..end].rfind('\n').map_or(0, |newline| newline + 1);
        if lstrip(&text[line_start..end]).starts_with("//") {
            at = line_start;
            continue;
        }
        let Some((start, inner)) = spans.get(&end) else {
            return found;
        };
        found.push(inner.clone());
        at = *start;
    }
}

/// The module name of a `mod x;` at `at`, an optional visibility before it.
fn declaration_at(text: &str, at: usize) -> Option<String> {
    let blanks = |s: &str| s.len() - s.trim_start_matches([' ', '\t']).len();
    let mut rest = &text[at..];
    if let Some(after_pub) = rest.strip_prefix("pub") {
        let mut tail = after_pub;
        if tail.starts_with('(') {
            if let Some(close) = tail
                .find([')', '\n'])
                .filter(|&i| tail.as_bytes()[i] == b')')
            {
                tail = &tail[close + 1..];
            }
        }
        let gap = blanks(tail);
        if gap > 0 {
            rest = &tail[gap..];
        }
    }
    let after_mod = rest.strip_prefix("mod")?;
    let gap = blanks(after_mod);
    if gap == 0 {
        return None;
    }
    let name_text = &after_mod[gap..];
    if !name_text.starts_with(is_word_start) {
        return None;
    }
    let end = name_text
        .find(|c: char| !is_word(c))
        .unwrap_or(name_text.len());
    let after_name = &name_text[end..];
    after_name[blanks(after_name)..]
        .starts_with(';')
        .then(|| name_text[..end].to_string())
}

/// `(where it starts, x)` of every `mod x;` that starts its line, or follows attributes that
/// do.
fn module_declarations(text: &str) -> Vec<(usize, String)> {
    let mut found = Vec::new();
    for start in line_starts(text) {
        let mut at = past_blanks(text, start);
        while text[at..].starts_with("#[") {
            let Some(end) = attribute_end(text, at) else {
                break;
            };
            at = past_blanks(text, end);
        }
        if let Some(name) = declaration_at(text, at) {
            found.push((at, name));
        }
    }
    found
}

/// The predicate of an attribute that is a `cfg`, from what its brackets hold.
fn cfg_of(inner: &str) -> Result<Option<Predicate>, String> {
    let stripped = strip(inner);
    let Some(after) = stripped.strip_prefix("cfg") else {
        return Ok(None);
    };
    if !lstrip(after).starts_with('(') {
        return Ok(None);
    }
    let opening = stripped.find('(').expect("a parenthesis follows");
    match closing_parenthesis(stripped, opening) {
        Some(closing) if strip(&stripped[closing + 1..]).is_empty() => {
            parse_cfg(&stripped[opening + 1..closing]).map(Some)
        }
        _ => Ok(None),
    }
}

/// The file a `path = ".."` attribute names.
fn path_of(inner: &str) -> Option<String> {
    let rest = strip(inner).strip_prefix("path")?;
    let rest = lstrip(rest).strip_prefix('=')?;
    let rest = lstrip(rest).strip_prefix('"')?;
    let (name, tail) = rest.split_once('"')?;
    (!name.is_empty() && tail.is_empty()).then(|| name.to_string())
}

/// The guards of the module tree under `root` (a path of the tree), each under the `cfg` of
/// every module it is in: an outer `#[cfg]` on a `mod x;`, an inner `#![cfg]` of the file. A
/// module's file is found as rustc finds it, `#[path]` first.
fn module_guards(
    read: &dyn Fn(&str) -> Option<String>,
    root: &str,
) -> Result<Vec<Predicate>, String> {
    let mut found = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut work: Vec<(String, Vec<Predicate>, bool)> = vec![(normpath(root), Vec::new(), true)];
    while let Some((path, mut gate, owns_directory)) = work.pop() {
        if !seen.insert(path.clone()) {
            continue;
        }
        let Some(text) = read(&path) else {
            continue;
        };
        for start in line_starts(&text) {
            let at = past_blanks(&text, start);
            if !text[at..].starts_with("#![cfg(") {
                continue;
            }
            let opening = at + "#![cfg".len();
            if let Some(closing) = closing_parenthesis(&text, opening) {
                gate.push(parse_cfg(&text[opening + 1..closing])?);
            }
        }
        for guard in guards(&text)? {
            let mut all = gate.clone();
            all.push(guard);
            found.push(Predicate::All(all));
        }
        let spans = attribute_spans(&text);
        let parent = dirname(&path);
        let directory = if owns_directory {
            parent.clone()
        } else {
            let stem = basename(&path)
                .strip_suffix(".rs")
                .unwrap_or(basename(&path));
            join(&parent, stem)
        };
        for (at, name) in module_declarations(&text) {
            let above = attributes_above(&text, &spans, at);
            let mut inner_gate = gate.clone();
            for inner in &above {
                if let Some(predicate) = cfg_of(inner)? {
                    inner_gate.push(predicate);
                }
            }
            if let Some(named) = above.iter().find_map(|inner| path_of(inner)) {
                work.push((normpath(&join(&parent, &named)), inner_gate, true));
                continue;
            }
            work.push((
                normpath(&join(&join(&directory, &name), "mod.rs")),
                inner_gate.clone(),
                true,
            ));
            work.push((
                normpath(&join(&directory, &format!("{name}.rs"))),
                inner_gate,
                false,
            ));
        }
    }
    Ok(found)
}

/// The guards a build compiles of `package`, read from `corpus`: its library's, and its
/// binaries' when it is the package built (`built`).
fn corpus_guards(corpus: &Corpus, package: &J, built: bool) -> Result<Vec<Predicate>, String> {
    let root = corpus
        .root()
        .map(|root| format!("{}/", root.display()))
        .unwrap_or_default();
    let read = |path: &str| corpus.text(path).ok().flatten().map(str::to_string);
    let mut found = Vec::new();
    let targets = match package.get("targets") {
        Some(J::List(targets)) => targets.as_slice(),
        _ => &[],
    };
    for target in targets {
        let kinds = names_of(target.get("kind"));
        let compiled = kinds.iter().any(|k| {
            if built {
                DOCUMENTED_KINDS.contains(&k.as_str())
            } else {
                LIBRARY_KINDS.contains(&k.as_str())
            }
        });
        let Some(src) = target
            .get("src_path")
            .and_then(J::as_str)
            .and_then(|path| path.strip_prefix(&root))
        else {
            continue;
        };
        if compiled {
            found.extend(module_guards(&read, src)?);
        }
    }
    Ok(found)
}

/// What a build of one workspace member turns on: `(member -> its features on, member -> the
/// dependencies it enables)`.
type Activation = (
    BTreeMap<String, BTreeSet<String>>,
    BTreeMap<String, BTreeSet<String>>,
);

/// One step of an activation.
enum Step {
    Feature(String, String),
    Dependency(String, String),
    Inner(String, String, String),
}

/// How a workspace reads the guards of one of its members.
type GuardsOf<'a> = Box<dyn Fn(&J, bool) -> Result<Vec<Predicate>, String> + 'a>;

/// The workspace members a build of one of them compiles, with the features each gets, and the
/// guards each states. A dependency that is not a member is not followed.
struct Workspace<'a> {
    packages: BTreeMap<String, J>,
    features: BTreeMap<String, Features>,
    guards_of: GuardsOf<'a>,
    guards_read: RefCell<BTreeMap<(String, bool), Vec<Predicate>>>,
    dependencies_read: RefCell<BTreeMap<String, BTreeMap<String, Vec<J>>>>,
}

impl<'a> Workspace<'a> {
    fn new(packages: &[J], guards_of: GuardsOf<'a>) -> Workspace<'a> {
        let mut by_name = BTreeMap::new();
        let mut features = BTreeMap::new();
        for package in packages {
            let name = package.get("name").and_then(J::as_str).unwrap_or_default();
            features.insert(name.to_string(), features_of(package));
            by_name.insert(name.to_string(), package.clone());
        }
        Workspace {
            packages: by_name,
            features,
            guards_of,
            guards_read: RefCell::new(BTreeMap::new()),
            dependencies_read: RefCell::new(BTreeMap::new()),
        }
    }

    /// The guards of member `name`, in the order its sources hold them.
    fn guards(&self, name: &str, built: bool) -> Result<Vec<Predicate>, String> {
        let key = (name.to_string(), built);
        if let Some(found) = self.guards_read.borrow().get(&key) {
            return Ok(found.clone());
        }
        let package = &self.packages[name];
        let found = (self.guards_of)(package, built).map_err(|error| format!("{name}: {error}"))?;
        self.guards_read.borrow_mut().insert(key, found.clone());
        Ok(found)
    }

    /// Member `name`'s normal dependencies by the name its features use for them. One declared
    /// for a target is taken unless its `cfg` holds on none.
    fn dependencies(&self, name: &str) -> Result<BTreeMap<String, Vec<J>>, String> {
        if let Some(found) = self.dependencies_read.borrow().get(name) {
            return Ok(found.clone());
        }
        let mut by_key: BTreeMap<String, Vec<J>> = BTreeMap::new();
        let declared = match self.packages[name].get("dependencies") {
            Some(J::List(items)) => items.as_slice(),
            _ => &[],
        };
        for dependency in declared {
            if !matches!(dependency.get("kind"), None | Some(J::Null)) {
                continue;
            }
            if let Some(cfg) = dependency
                .get("target")
                .and_then(J::as_str)
                .and_then(|t| t.strip_prefix("cfg("))
                .and_then(|t| t.strip_suffix(')'))
            {
                if evaluate(&parse_cfg(cfg)?, &BTreeSet::new()) == Some(false) {
                    continue;
                }
            }
            let key = dependency
                .get("rename")
                .and_then(J::as_str)
                .filter(|r| !r.is_empty())
                .or_else(|| dependency.get("name").and_then(J::as_str))
                .unwrap_or_default();
            by_key
                .entry(key.to_string())
                .or_default()
                .push(dependency.clone());
        }
        self.dependencies_read
            .borrow_mut()
            .insert(name.to_string(), by_key.clone());
        Ok(by_key)
    }

    /// What a build of `root` with exactly `features` turns on. A `dep?/x` turns `x` on where
    /// the dependency is enabled, or where `weak` holds it enabled: a build of one feature asked
    /// what it contributes to a build `weak` describes.
    fn activation(
        &self,
        root: &str,
        features: &[String],
        weak: Option<&BTreeMap<String, BTreeSet<String>>>,
    ) -> Result<Activation, String> {
        let mut on: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut enabled: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut waiting: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
        let mut work: VecDeque<Step> = VecDeque::new();
        let start = |name: &str,
                     on: &mut BTreeMap<String, BTreeSet<String>>,
                     enabled: &mut BTreeMap<String, BTreeSet<String>>,
                     work: &mut VecDeque<Step>|
         -> Result<(), String> {
            if on.contains_key(name) {
                return Ok(());
            }
            on.insert(name.to_string(), BTreeSet::new());
            enabled.insert(name.to_string(), BTreeSet::new());
            for (key, declared) in self.dependencies(name)? {
                let optional = |d: &J| matches!(d.get("optional"), Some(J::Bool(true)));
                if !declared.iter().all(optional) {
                    work.push_back(Step::Dependency(name.to_string(), key));
                }
            }
            Ok(())
        };
        start(root, &mut on, &mut enabled, &mut work)?;
        work.extend(
            features
                .iter()
                .map(|f| Step::Feature(root.to_string(), f.clone())),
        );
        while let Some(step) = work.pop_front() {
            match step {
                Step::Feature(name, feature) => {
                    let own = &self.features[&name];
                    let Some((_, entries)) = own.iter().find(|(n, _)| *n == feature) else {
                        continue;
                    };
                    if !on.get_mut(&name).expect("started").insert(feature.clone()) {
                        continue;
                    }
                    for entry in entries {
                        if let Some(key) = entry.strip_prefix("dep:") {
                            work.push_back(Step::Dependency(name.clone(), key.to_string()));
                        } else if let Some((key, inner)) = entry.split_once('/') {
                            if let Some(key) = key.strip_suffix('?') {
                                let held = enabled[&name].contains(key)
                                    || weak.is_some_and(|w| {
                                        w.get(&name).is_some_and(|keys| keys.contains(key))
                                    });
                                if held {
                                    work.push_back(Step::Dependency(name.clone(), key.to_string()));
                                    work.push_back(Step::Inner(
                                        name.clone(),
                                        key.to_string(),
                                        inner.to_string(),
                                    ));
                                } else {
                                    waiting
                                        .entry((name.clone(), key.to_string()))
                                        .or_default()
                                        .push(inner.to_string());
                                }
                            } else {
                                work.push_back(Step::Dependency(name.clone(), key.to_string()));
                                work.push_back(Step::Inner(
                                    name.clone(),
                                    key.to_string(),
                                    inner.to_string(),
                                ));
                            }
                        } else if has(own, entry) {
                            work.push_back(Step::Feature(name.clone(), entry.clone()));
                        } else {
                            work.push_back(Step::Dependency(name.clone(), entry.clone()));
                        }
                    }
                }
                Step::Dependency(name, key) => {
                    let all = self.dependencies(&name)?;
                    let Some(declared) = all.get(&key) else {
                        continue;
                    };
                    if !enabled.get_mut(&name).expect("started").insert(key.clone()) {
                        continue;
                    }
                    for dependency in declared {
                        let member = dependency
                            .get("name")
                            .and_then(J::as_str)
                            .unwrap_or_default();
                        if !self.packages.contains_key(member) {
                            continue;
                        }
                        start(member, &mut on, &mut enabled, &mut work)?;
                        if !matches!(
                            dependency.get("uses_default_features"),
                            Some(J::Bool(false))
                        ) {
                            work.push_back(Step::Feature(
                                member.to_string(),
                                "default".to_string(),
                            ));
                        }
                        for f in names_of(dependency.get("features")) {
                            work.push_back(Step::Feature(member.to_string(), f));
                        }
                    }
                    for inner in waiting
                        .remove(&(name.clone(), key.clone()))
                        .unwrap_or_default()
                    {
                        work.push_back(Step::Inner(name.clone(), key.clone(), inner));
                    }
                }
                Step::Inner(name, key, inner) => {
                    let all = self.dependencies(&name)?;
                    for dependency in all.get(&key).map(Vec::as_slice).unwrap_or_default() {
                        let member = dependency
                            .get("name")
                            .and_then(J::as_str)
                            .unwrap_or_default();
                        if self.packages.contains_key(member) {
                            start(member, &mut on, &mut enabled, &mut work)?;
                            work.push_back(Step::Feature(member.to_string(), inner.clone()));
                        }
                    }
                }
            }
        }
        Ok((on, enabled))
    }

    /// The guards that fire in a build of `root` with `features`, by member in name order.
    fn firing(
        &self,
        root: &str,
        on: &BTreeMap<String, BTreeSet<String>>,
    ) -> Result<Vec<(String, Predicate)>, String> {
        let mut found = Vec::new();
        for (name, features) in on {
            for guard in self.guards(name, name == root)? {
                if evaluate(&guard, features) == Some(true) {
                    found.push((name.clone(), guard));
                }
            }
        }
        Ok(found)
    }

    /// `kept` less the least that leaves no guard of the build firing, or `None` when no giving
    /// up that spares `keeps` does (the script's docstring says which is the least).
    fn settle(
        &self,
        root: &str,
        kept: &[String],
        keeps: &BTreeSet<String>,
    ) -> Result<Option<Vec<String>>, String> {
        let order: BTreeMap<String, usize> = self.features[root]
            .iter()
            .enumerate()
            .map(|(index, (name, _))| (name.clone(), index))
            .collect();
        let mut dead: BTreeSet<BTreeSet<String>> = BTreeSet::new();
        self.walk(root, kept.to_vec(), keeps, &order, &mut dead)
    }

    fn walk(
        &self,
        root: &str,
        current: Vec<String>,
        keeps: &BTreeSet<String>,
        order: &BTreeMap<String, usize>,
        dead: &mut BTreeSet<BTreeSet<String>>,
    ) -> Result<Option<Vec<String>>, String> {
        let key: BTreeSet<String> = current.iter().cloned().collect();
        if dead.contains(&key) {
            return Ok(None);
        }
        let (on, enabled) = self.activation(root, &current, None)?;
        let firing = self.firing(root, &on)?;
        if firing.is_empty() {
            return Ok(Some(current));
        }
        let (base, _) = self.activation(root, &[], Some(&enabled))?;
        let switchable = |name: &str, guard: &Predicate| -> Vec<String> {
            predicate_features(guard)
                .into_iter()
                .filter(|f| {
                    on.get(name).is_some_and(|set| set.contains(f))
                        && !base.get(name).is_some_and(|set| set.contains(f))
                })
                .collect()
        };
        if firing
            .iter()
            .any(|(name, guard)| switchable(name.as_str(), guard).is_empty())
        {
            dead.insert(key);
            return Ok(None);
        }
        let (name, guard) = &firing[0];
        let atoms = switchable(name.as_str(), guard);
        let mut singles: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for f in &current {
            let (single, _) = self.activation(root, std::slice::from_ref(f), Some(&enabled))?;
            singles.insert(f.clone(), single.get(name).cloned().unwrap_or_default());
        }
        let choices: Vec<Vec<String>> = if atoms.len() > GUARD_FEATURES_TRIED {
            vec![atoms.clone()]
        } else {
            combinations(&atoms)
        };
        let mut options: Vec<(BTreeSet<String>, Vec<String>)> = Vec::new();
        for chosen in choices {
            let removal: BTreeSet<String> = current
                .iter()
                .filter(|f| chosen.iter().any(|a| singles[*f].contains(a)))
                .cloned()
                .collect();
            if removal.is_empty()
                || !removal.is_disjoint(keeps)
                || options.iter().any(|(r, _)| *r == removal)
            {
                continue;
            }
            let rest: Vec<String> = current
                .iter()
                .filter(|f| !removal.contains(*f))
                .cloned()
                .collect();
            let (after, _) = self.activation(root, &rest, None)?;
            if after
                .get(name)
                .is_some_and(|set| evaluate(guard, set) == Some(true))
            {
                continue;
            }
            options.push((removal, rest));
        }
        let rank = |removal: &BTreeSet<String>| -> (usize, Vec<usize>) {
            let mut indices: Vec<usize> = removal.iter().map(|f| order[f]).collect();
            indices.sort_unstable();
            (removal.len(), indices)
        };
        options.sort_by_key(|(removal, _)| rank(removal));
        for (_, rest) in options {
            if let Some(settled) = self.walk(root, rest, keeps, order, dead)? {
                return Ok(Some(settled));
            }
        }
        dead.insert(key);
        Ok(None)
    }
}

/// Every non-empty combination of `items`, by size and then in their order, as Python's
/// `itertools.combinations` gives them size by size.
fn combinations(items: &[String]) -> Vec<Vec<String>> {
    fn extend(
        items: &[String],
        size: usize,
        from: usize,
        prefix: &mut Vec<String>,
        out: &mut Vec<Vec<String>>,
    ) {
        if prefix.len() == size {
            out.push(prefix.clone());
            return;
        }
        for (at, item) in items.iter().enumerate().skip(from) {
            prefix.push(item.clone());
            extend(items, size, at + 1, prefix, out);
            prefix.pop();
        }
    }
    let mut out = Vec::new();
    for size in 1..=items.len() {
        extend(items, size, 0, &mut Vec::new(), &mut out);
    }
    out
}

/// One reduced configuration: its label, its largest set, the features given up, the kept.
type Point = (String, String, Vec<String>, Vec<String>);

/// Every largest set without one feature it holds, one per distinct compiled crate, each settled
/// against the guards of `workspace`.
fn reduced_points(
    package: &J,
    named: &BTreeSet<String>,
    workspace: &Workspace,
) -> Result<Vec<Point>, String> {
    let root = package.get("name").and_then(J::as_str).unwrap_or_default();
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
            let set_keeps: BTreeSet<String> = set_keeps.into_iter().collect();
            let Some(kept) = workspace.settle(root, &kept, &set_keeps)? else {
                continue;
            };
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
fn reduced_sets(
    package: &J,
    named: &BTreeSet<String>,
    workspace: &Workspace,
) -> Result<Vec<Set>, String> {
    Ok(reduced_points(package, named, workspace)?
        .into_iter()
        .map(|(label, _, _, kept)| (label, kept))
        .collect())
}

/// `[(label, cargo arguments)]`, one per reduced configuration of the crate, its guards and
/// those of the members it builds read from `corpus`.
fn reduced_arguments(package: &J, packages: &[J], corpus: &Corpus) -> Result<Vec<Set>, String> {
    let texts = documented_texts(package, corpus);
    let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
    let named = named_features(&features_of(package), &texts);
    let workspace = Workspace::new(
        packages,
        Box::new(|member: &J, built: bool| corpus_guards(corpus, member, built)),
    );
    Ok(reduced_sets(package, &named, &workspace)?
        .into_iter()
        .map(|(name, kept)| (name, features_argument(&kept)))
        .collect())
}

/// Every workspace member, as `cargo metadata --no-deps` describes it; the error is the run's
/// own report.
fn workspace_packages(corpus: &Corpus) -> Result<Vec<J>, Report> {
    let run = corpus
        .cargo_metadata("", &["--no-deps", "--format-version", "1"])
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
    match J::from_serde(metadata).get("packages") {
        Some(J::List(packages)) => Ok(packages.clone()),
        _ => Ok(Vec::new()),
    }
}

/// The workspace member `crate_name` of `packages`; the error is the run's own report.
fn workspace_package(packages: &[J], crate_name: &str) -> Result<J, Report> {
    packages
        .iter()
        .find(|p| p.get("name").and_then(J::as_str) == Some(crate_name))
        .cloned()
        .ok_or_else(|| {
            Report::refused(format!(
                "doc-feature-sets: {crate_name} is not a workspace member"
            ))
        })
}

/// The modes the script answers for a crate.
#[derive(Clone, Copy)]
enum Mode {
    Largest,
    Reduced,
    Tests,
}

fn configurations(
    mode: Mode,
    package: &J,
    packages: &[J],
    corpus: &Corpus,
) -> Result<Configurations, String> {
    let some = |sets: Vec<Set>| -> Configurations {
        sets.into_iter().map(|(l, a)| (l, Some(a))).collect()
    };
    Ok(match mode {
        Mode::Largest => some(cargo_arguments(package)?),
        Mode::Reduced => some(reduced_arguments(package, packages, corpus)?),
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
    let sets = reduced_sets(&lone, &named, &unguarded(&lone))?;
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
        reduced_sets(&lone, &BTreeSet::new(), &unguarded(&lone))?.is_empty(),
        "a crate that names no feature has a reduction"
    );

    let twin = package_of(
        dict(vec![("a", list(&[])), ("b", list(&[])), ("c", list(&[]))]),
        J::List(vec![named_set("no-a", &["a"]), named_set("no-b", &["b"])]),
        vec![],
    );
    let labels_of = |named: &[&str]| -> Result<Vec<String>, String> {
        Ok(reduced_sets(&twin, &set_of(named), &unguarded(&twin))?
            .into_iter()
            .map(|(l, _)| l)
            .collect())
    };
    let labels = labels_of(&["a", "b", "c"])?;
    ensure!(
        labels == ["no-a-without-b", "no-a-without-c", "no-b-without-c"],
        "{labels:?}"
    );
    let points = reduced_points(&twin, &set_of(&["a", "b", "c"]), &unguarded(&twin))?;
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
    let heap = selector(list(&["alloc"]));
    let kept_labels: Vec<String> = reduced_sets(&heap, &every, &unguarded(&heap))?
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
    let free = selector(list(&[]));
    let free_labels: Vec<String> = reduced_sets(&free, &every, &unguarded(&free))?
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

fn feature(name: &str) -> Predicate {
    Predicate::Feature(name.to_string())
}

fn other(text: &str) -> Predicate {
    Predicate::Other(text.to_string())
}

fn not(predicate: Predicate) -> Predicate {
    Predicate::Not(Box::new(predicate))
}

/// A workspace of `packages` whose guards are the texts `sources` gives by package name.
fn guarded<'a>(packages: &[J], sources: Vec<(&'a str, &'a str)>) -> Workspace<'a> {
    let by_name: BTreeMap<&str, &str> = sources.into_iter().collect();
    Workspace::new(
        packages,
        Box::new(move |package: &J, _built: bool| {
            let name = package.get("name").and_then(J::as_str).unwrap_or_default();
            guards(by_name.get(name).copied().unwrap_or_default())
        }),
    )
}

/// A workspace of `package` alone, with no guard.
fn unguarded(package: &J) -> Workspace<'static> {
    Workspace::new(
        std::slice::from_ref(package),
        Box::new(|_: &J, _: bool| Ok(Vec::new())),
    )
}

fn dependency(entries: Vec<(&str, J)>) -> J {
    let mut items = vec![
        ("kind", J::Null),
        ("optional", J::Bool(false)),
        ("uses_default_features", J::Bool(false)),
        ("features", list(&[])),
        ("target", J::Null),
    ];
    for (key, value) in entries {
        match items.iter_mut().find(|(k, _)| *k == key) {
            Some(item) => item.1 = value,
            None => items.push((key, value)),
        }
    }
    dict(items)
}

fn on_map(items: &[(&str, &[&str])]) -> BTreeMap<String, BTreeSet<String>> {
    items
        .iter()
        .map(|(name, features)| (name.to_string(), set_of(features)))
        .collect()
}

/// The guards: how a `cfg` is read, which items are guards, and what a reduction gives up with
/// its feature so that none fires.
fn selftest_guards() -> Result<(), String> {
    let read = parse_cfg(r#"all(feature = "a", not(any(unix, target_os = "linux")),)"#)?;
    ensure!(
        read == Predicate::All(vec![
            feature("a"),
            not(Predicate::Any(vec![
                other("unix"),
                other(r#"target_os = "linux""#)
            ])),
        ]),
        "{read:?}"
    );
    let on = set_of(&["a"]);
    let value = |text: &str| parse_cfg(text).map(|p| evaluate(&p, &on));
    ensure!(
        value(r#"all(feature = "a", not(feature = "b"))"#)? == Some(true),
        "a feature on and one off"
    );
    ensure!(
        value(r#"all(feature = "a", not(target_os = "linux"))"#)?.is_none(),
        "a target decided"
    );
    ensure!(
        value(r#"any(feature = "a", unix)"#)? == Some(true),
        "any of one on"
    );
    ensure!(
        value(r#"all(feature = "b", unix)"#)? == Some(false),
        "all of one off"
    );
    ensure!(
        value("any()")? == Some(false) && value("all()")? == Some(true),
        "the empty any and all"
    );
    for bad in [
        r#"all(feature = "a""#,
        "feature =",
        r#"nope(feature = "a")"#,
        "not(unix, windows)",
        "all() b",
    ] {
        ensure!(parse_cfg(bad).is_err(), "read the cfg {}", py_repr_str(bad));
    }

    let text = [
        "#[cfg(all(",
        r#"    feature = "mat", // the policies"#,
        r#"    not(any(feature = "tls", feature = "quic"))"#,
        "))]",
        "// why it is refused",
        r#"compile_error!("refused");"#,
        r#"#[cfg(feature = "tls")]"#,
        "mod tls;",
        r#"/// #[cfg(feature = "doc")] compile_error!("in a doc comment");"#,
        r#"    #[cfg(feature = "inner")]"#,
        r#"    ::core::compile_error!("indented, by path");"#,
        r#"#[cfg(feature = "s")] const S: &str = "compile_error!(";"#,
    ]
    .join("\n");
    let found = guards(&text)?;
    let want = vec![
        parse_cfg(r#"all(feature = "mat", not(any(feature = "tls", feature = "quic")))"#)?,
        feature("inner"),
    ];
    ensure!(found == want, "{found:?}");

    let lib = [
        r#"#[cfg(feature = "posix")]"#,
        "mod posix;",
        "#[cfg(windows)] mod win;",
        r#"#[cfg(feature = "x")]"#,
        "// the odd one",
        r#"#[path = "other/odd.rs"]"#,
        "pub(crate) mod odd;",
        "mod plain;",
        r#"#[cfg(feature = "a")]"#,
        r#"compile_error!("root");"#,
    ]
    .join("\n");
    let tree: BTreeMap<&str, &str> = BTreeMap::from([
        ("c/src/lib.rs", lib.as_str()),
        ("c/src/posix.rs", "mod inner;\n"),
        (
            "c/src/posix/inner.rs",
            "#[cfg(not(feature = \"alloc\"))]\ncompile_error!(\"inner\");\n",
        ),
        (
            "c/src/win/mod.rs",
            "#[cfg(not(feature = \"alloc\"))]\ncompile_error!(\"win\");\n",
        ),
        (
            "c/src/other/odd.rs",
            "#![cfg(feature = \"y\")]\n#[cfg(feature = \"b\")]\ncompile_error!(\"odd\");\n",
        ),
        ("c/src/plain.rs", "// nothing\n"),
        (
            "c/src/orphan.rs",
            "#[cfg(feature = \"b\")]\ncompile_error!(\"orphan\");\n",
        ),
    ]);
    let read_tree = |path: &str| tree.get(path).map(|text| text.to_string());
    let mut walked = module_guards(&read_tree, "c/src/lib.rs")?;
    let mut expected = vec![
        Predicate::All(vec![feature("a")]),
        Predicate::All(vec![feature("posix"), not(feature("alloc"))]),
        Predicate::All(vec![other("windows"), not(feature("alloc"))]),
        Predicate::All(vec![feature("x"), feature("y"), feature("b")]),
    ];
    let posix = set_of(&["posix"]);
    ensure!(
        evaluate(&expected[1], &posix) == Some(true) && evaluate(&expected[2], &posix).is_none(),
        "the posix guard fires without alloc and the Windows one is a target's"
    );
    walked.sort();
    expected.sort();
    ensure!(walked == expected, "{walked:?}");

    let tls_crate = dict(vec![
        ("name", s("tls-crate")),
        (
            "features",
            dict(vec![
                ("link", list(&[])),
                ("tls", list(&["mat", "roots"])),
                ("quic", list(&["mat", "roots"])),
                ("mat", list(&[])),
                ("roots", list(&[])),
                ("other", list(&[])),
            ]),
        ),
    ]);
    let tls_guard = [
        r#"#[cfg(all(any(feature = "mat", feature = "roots"), not(any(feature = "tls", feature = "quic"))))]"#,
        r#"compile_error!("a TLS policy with no TLS link");"#,
    ]
    .join("\n");
    let workspace = guarded(
        std::slice::from_ref(&tls_crate),
        vec![("tls-crate", tls_guard.as_str())],
    );
    let every = set_of(&["link", "tls", "quic", "mat", "roots", "other"]);
    let points = reduced_points(&tls_crate, &every, &workspace)?;
    let read_points: Vec<(String, Vec<String>, Vec<String>)> = points
        .into_iter()
        .map(|(label, _, given, kept)| (label, given, kept))
        .collect();
    let point = |label: &str, given: &[&str], kept: &[&str]| {
        (label.to_string(), strings(given), strings(kept))
    };
    ensure!(
        read_points
            == vec![
                point(
                    "all-without-link",
                    &["link"],
                    &["tls", "quic", "mat", "roots", "other"]
                ),
                point(
                    "all-without-tls",
                    &["tls"],
                    &["link", "quic", "mat", "roots", "other"]
                ),
                point(
                    "all-without-quic",
                    &["quic"],
                    &["link", "tls", "mat", "roots", "other"]
                ),
                point("all-without-mat", &["mat", "roots"], &["link", "other"]),
                point(
                    "all-without-other",
                    &["other"],
                    &["link", "tls", "quic", "mat", "roots"]
                ),
            ],
        "{read_points:?}"
    );

    let abi = dict(vec![
        ("name", s("abi")),
        (
            "features",
            dict(vec![
                ("lock", list(&["clock?/sync"])),
                ("events", list(&["dep:clock", "clock/ring"])),
                ("hlc", list(&["clock?/hlc"])),
                ("default", list(&["lock", "events"])),
                ("quiet", list(&[])),
            ]),
        ),
        (
            "dependencies",
            J::List(vec![dependency(vec![
                ("name", s("clock")),
                ("rename", J::Null),
                ("optional", J::Bool(true)),
            ])]),
        ),
    ]);
    let clock = dict(vec![
        ("name", s("clock")),
        (
            "features",
            dict(vec![
                ("sync", list(&[])),
                ("ring", list(&[])),
                ("hlc", list(&[])),
                ("std", list(&[])),
            ]),
        ),
    ]);
    let clock_guard = [
        r#"#[cfg(all(any(feature = "ring", feature = "hlc"), not(any(feature = "std", feature = "sync"))))]"#,
        r#"compile_error!("takes the lock");"#,
    ]
    .join("\n");
    let graph = guarded(
        &[abi.clone(), clock.clone()],
        vec![("clock", clock_guard.as_str())],
    );
    let (on, _) = graph.activation("abi", &strings(&["events", "hlc"]), None)?;
    ensure!(
        on == on_map(&[("abi", &["events", "hlc"]), ("clock", &["ring", "hlc"])]),
        "{on:?}"
    );
    let (on, _) = graph.activation("abi", &strings(&["hlc"]), None)?;
    ensure!(on == on_map(&[("abi", &["hlc"])]), "{on:?}");
    let abi_named = set_of(&["lock", "events", "hlc", "quiet"]);
    let without_lock = |workspace: &Workspace| -> Result<Vec<String>, String> {
        Ok(reduced_sets(&abi, &abi_named, workspace)?
            .into_iter()
            .find(|(label, _)| label == "all-without-lock")
            .map(|(_, kept)| kept)
            .unwrap_or_default())
    };
    let settled = without_lock(&graph)?;
    ensure!(settled == strings(&["hlc", "quiet"]), "{settled:?}");
    let unchecked = without_lock(&unguarded(&abi))?;
    ensure!(
        unchecked == strings(&["events", "hlc", "quiet"]),
        "{unchecked:?}"
    );

    let edges = dict(vec![
        ("name", s("edges")),
        ("features", dict(vec![])),
        (
            "dependencies",
            J::List(vec![
                dependency(vec![
                    ("name", s("clock")),
                    ("features", list(&["ring"])),
                    ("target", s("cfg(unix)")),
                ]),
                dependency(vec![
                    ("name", s("clock")),
                    ("rename", s("never")),
                    ("features", list(&["hlc"])),
                    ("target", s("cfg(any())")),
                ]),
                dependency(vec![
                    ("name", s("clock")),
                    ("rename", s("tests")),
                    ("kind", s("dev")),
                    ("features", list(&["std"])),
                ]),
            ]),
        ),
    ]);
    let (on, _) = guarded(&[edges, clock], vec![]).activation("edges", &[], None)?;
    ensure!(
        on == on_map(&[("edges", &[]), ("clock", &["ring"])]),
        "{on:?}"
    );

    let systems = package_of(
        dict(vec![
            ("os", list(&[])),
            ("zephyr", list(&[])),
            ("extra", list(&[])),
        ]),
        J::List(vec![
            named_set("host", &["zephyr"]),
            named_set("image", &["os"]),
        ]),
        vec![],
    );
    let systems = match systems {
        J::Dict(mut items) => {
            items.push(("name".to_string(), s("systems")));
            J::Dict(items)
        }
        package => package,
    };
    let no_system =
        "#[cfg(not(any(feature = \"os\", feature = \"zephyr\")))]\ncompile_error!(\"none\");";
    let labels: Vec<String> = reduced_sets(
        &systems,
        &set_of(&["os", "zephyr", "extra"]),
        &guarded(std::slice::from_ref(&systems), vec![("systems", no_system)]),
    )?
    .into_iter()
    .map(|(label, _)| label)
    .collect();
    ensure!(
        labels == ["host-without-extra", "image-without-extra"],
        "{labels:?}"
    );

    let kept_a = |keeps: &[&str], guard: &str| -> Result<Vec<String>, String> {
        let package = dict(vec![
            ("name", s("kept")),
            (
                "features",
                dict(vec![("a", list(&[])), ("b", list(&[])), ("c", list(&[]))]),
            ),
            (
                "metadata",
                dict(vec![(
                    METADATA_KEY,
                    dict(vec![(
                        "feature-sets",
                        J::List(vec![dict(vec![
                            ("name", s("all")),
                            ("except", list(&[])),
                            (KEEPS_KEY, list(keeps)),
                        ])]),
                    )]),
                )]),
            ),
        ]);
        let workspace = guarded(std::slice::from_ref(&package), vec![("kept", guard)]);
        Ok(
            reduced_sets(&package, &set_of(&["a", "b", "c"]), &workspace)?
                .into_iter()
                .map(|(label, kept)| format!("{label}={}", kept.join(",")))
                .collect(),
        )
    };
    let needs_b =
        "#[cfg(all(feature = \"a\", not(feature = \"b\")))]\ncompile_error!(\"a needs b\");";
    let kept = kept_a(&["a"], needs_b)?;
    ensure!(kept == ["all-without-c=a,b"], "{kept:?}");
    let kept = kept_a(&[], needs_b)?;
    ensure!(
        kept == ["all-without-a=b,c", "all-without-b=c", "all-without-c=a,b"],
        "{kept:?}"
    );
    let on_linux =
        "#[cfg(all(feature = \"a\", not(target_os = \"linux\")))]\ncompile_error!(\"x\");";
    let kept = kept_a(&[], on_linux)?;
    ensure!(
        kept == [
            "all-without-a=b,c",
            "all-without-b=a,c",
            "all-without-c=a,b"
        ],
        "{kept:?}"
    );
    Ok(())
}

fn selftest() -> Report {
    let mut report = Report::default();
    let parts: [fn() -> Result<(), String>; 4] = [
        selftest_sets,
        selftest_targets,
        selftest_reduced,
        selftest_guards,
    ];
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
        let packages = match workspace_packages(corpus) {
            Ok(packages) => packages,
            Err(report) => return report,
        };
        let package = match workspace_package(&packages, crate_name) {
            Ok(package) => package,
            Err(report) => return report,
        };
        match configurations(mode, &package, &packages, corpus) {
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
    fn doc_feature_sets_guards_settle_the_reductions() {
        assert_eq!(selftest_guards(), Ok(()));
    }

    #[test]
    fn doc_feature_sets_reads_guards_under_the_modules_of_the_corpus() {
        let corpus = Corpus::in_memory([
            (
                "crates/c/src/lib.rs",
                "#[cfg(feature = \"posix\")]\nmod sys;\n#[cfg(feature = \"a\")]\ncompile_error!(\"a\");\n",
            ),
            (
                "crates/c/src/sys.rs",
                "#[cfg(not(feature = \"alloc\"))]\ncompile_error!(\"sys\");\n",
            ),
            (
                "crates/c/src/main.rs",
                "#[cfg(feature = \"bin\")]\ncompile_error!(\"bin\");\n",
            ),
        ]);
        let package = dict(vec![(
            "targets",
            J::List(vec![
                dict(vec![
                    ("kind", list(&["lib"])),
                    ("src_path", s("crates/c/src/lib.rs")),
                ]),
                dict(vec![
                    ("kind", list(&["bin"])),
                    ("src_path", s("crates/c/src/main.rs")),
                ]),
            ]),
        )]);
        let library = vec![
            Predicate::All(vec![feature("a")]),
            Predicate::All(vec![feature("posix"), not(feature("alloc"))]),
        ];
        assert_eq!(corpus_guards(&corpus, &package, false), Ok(library.clone()));
        let mut built = library;
        built.push(Predicate::All(vec![feature("bin")]));
        let mut read = corpus_guards(&corpus, &package, true).expect("the guards read");
        read.sort();
        built.sort();
        assert_eq!(read, built);
    }

    #[test]
    fn doc_feature_sets_answers_a_crate_and_its_two_modes_alone() {
        // No tree: a mode it answers says so of the workspace, and one it does not is a usage error first.
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let usage = |mode: &str| {
            let argv = [mode, "wz-session-core"].map(String::from);
            GATE.main(&cx, &argv).stderr.contains("Usage:")
        };
        assert_eq!(
            ["--reduced", "--tests", "--clippy"].map(usage),
            [false, false, true]
        );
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
