// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `prose-features`: a cargo command written down in this tree names features that exist.
//!
//! The gate the pre-push hook and Layer C0 of `scripts/run-ci.sh` run, as `scripts/wz-verify.sh
//! prose_feature_gate`. It is the port of the script of the same name, whose output it gave byte
//! for byte; that script is deleted, and the rule is this file's. `scripts/run-ci.sh` runs it with
//! `--check`. The package features are read from `cargo metadata --no-deps` in `crates/`, through
//! the corpus's run of it.
//!
//! # The rule
//!
//! A cargo command written down in this tree (a `cargo` test, build, check, clippy, run, doc or
//! tree line with `--features`) names features its package has. The package is the command's `-p`,
//! or else the crate the file lives in, and every feature it names is adjudicated against `cargo
//! metadata`. A command this cannot resolve is a finding unless `UNRESOLVED_DECLARED` names its
//! file and token with the reason, and a declaration whose command no longer occurs is a finding
//! too. The frozen ledger under `docs/.atomic` and the records of `docs/hosted-red-acks.md` quote
//! commands as they ran and are out of the population. A form is adjudicated rather than a phrase
//! banned, because prose that describes a rename and prose that failed to follow it read the same
//! to a phrase list. It covers only this form of prose: a claim about the dependency graph in free
//! text has no form to adjudicate. No command in the tree naming a workspace feature is a failure,
//! and the selftest's fixtures are assembled rather than spelled so this file holds no command of
//! its own.
//!
//! # Differences from the script
//!
//! 1. The files read are the corpus's (README, case 12); Python reads `git ls-files`, tracked
//!    only, split on whitespace, so a tracked path holding a space is read here and skipped
//!    there.
//! 2. `cargo metadata` failing: Python dies with `RuntimeError` (a traceback, exit 1); the port
//!    prints `RuntimeError: cargo metadata failed: <stderr>` on stderr and exits 1.
//! 3. The selftest's fixture files are texts in memory, where Python writes them to a temporary
//!    directory. Like Python's, they are assembled rather than spelled, so the scan of this file
//!    finds no command in them.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::LazyLock;

use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

use crate::gate::{Context, Gate, Report};

use super::no_heap_ratchet_gate::pyjson::{self, Pj};

/// A cargo invocation of a verb that takes `--features`, on one line.
static CMD: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"cargo\s+(?:\+\S+\s+)?(?:test|build|check|clippy|run|doc|tree)\b([^\n]*)",
        pyre::NONE,
    )
});
static PKG: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"(?:-p|--package)[= ]+([A-Za-z0-9_-]+)", pyre::NONE));
static FEAT: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"--features[= ]+([A-Za-z0-9_,./-]+)", pyre::NONE));

/// A site whose package cannot be resolved, with why, keyed by (path, token).
const UNRESOLVED_DECLARED: &[((&str, &str), &str)] = &[
    (("scripts/lib/nondefault_legs.py", "x"), "the planner's selftest spells the command it shows for a leg of a fictional package `a` with a fictional feature, a fixture no workspace's metadata holds"),
    (("scripts/build-sce.sh", "cli"), "builds SCE's own `sce-codegen` after `cd \"$SCE_DIR\"`, so the package is a vendored foreign crate and this workspace's metadata cannot adjudicate its features"),
    (("docs/formal/README.md", "cli"), "the order of work builds SCE's own `sce-codegen` from the pin (`-p sce-build`, the package of `vendor/sce`), a vendored foreign crate whose features this workspace's metadata cannot adjudicate, the shape of the build-sce.sh row above"),
    (("scripts/kit-lane.sh", "get"), "builds `deploy/host-slot-node`, the asking image's responder, which is a standalone workspace of its own (`[workspace]` in its manifest) outside `crates/`, so this workspace's metadata cannot adjudicate its features; its `get` feature is the one that node's own `--get` needs"),
    (("scripts/run-ci.sh", "tls"), "Layer Z builds `deploy/host-slot-node` with `tls` for the fixed-memory secure-channel witness; that image is a standalone workspace of its own (`[workspace]` in its manifest) outside `crates/`, the shape of the kit-lane row above, so this workspace's metadata cannot adjudicate its features"),
    (("scripts/run-ci.sh", "declared"), "Layer C1st builds `deploy/host-slot-node`'s `declared-node` from the tracked generated constants of a node declaration; that image is a standalone workspace of its own (`[workspace]` in its manifest) outside `crates/`, the shape of the rows above, so this workspace's metadata cannot adjudicate its features"),
    (("scripts/lib/guarded_count_gate.py", "zenoh-config"), "a FIXTURE string naming an invented package (`demo-crate`), which is that gate's own test input rather than a command anyone runs"),
    (("scripts/lib/guarded_count_gate.py", "x"), "the same fixture, second invented package (`other-crate`)"),
    (("scripts/lib/lane_digest.py", "x"), concat!("a FIXTURE string in that script's `--selftest` that its car", "go-call reader parses, naming an invented package (`a`) and feature, its own test input rather than a command anyone runs")),
    (("tools/wz-verify/wz-verify/src/gates/lane_feature_membership_gate.rs", "harmless"), "the same shape as the two rows above: a FIXTURE string in that gate's selftest, naming an invented package (`demo`) and an invented feature, which is its own test input rather than a command anyone runs. The fixture is deliberately synthetic because the selftest INJECTS its package set, so naming a real package here would couple the fixture to the workspace and its `--features` would then have to name a real feature of that package too"),
    (("scripts/lib/lane_build_restore_gate.py", "a"), "a FIXTURE lane script in that gate's `--selftest`, invented package `demo`"),
    (("scripts/lib/lane_build_restore_gate.py", "b"), "the same fixture, the second invented feature of `demo`"),
    (("scripts/lib/lane_build_restore_gate.py", "nope"), "the same fixture's commented-out build, which the selftest asserts is not read as one"),
    (("scripts/lib/lane_build_restore_gate.py", "q"), "the same fixture, a build of `demo` stating another feature"),
    (("scripts/lib/preflight_shapes.py", "a"), "a FIXTURE lane script in that module's `--selftest` and the shapes it expects read from it, invented package `wz-a`"),
    (("scripts/lib/preflight_shapes.py", "b"), "the same fixture, the second invented feature of `wz-a`"),
    (("scripts/lib/preflight_shapes.py", "x"), "the same fixture, a set of two invented features of `wz-a` read as one shape"),
    (("scripts/lib/preflight_shapes.py", "y"), "the same fixture, the second feature of that set"),
    (("scripts/lib/preflight_shapes.py", "q"), "the same fixture, a build of `wz-a` with a test file stating another feature"),
    (("scripts/lib/preflight_shapes.py", "both"), "the same fixture's build that its lane refuses to see succeed, of an invented package `wz-refused`, which the selftest asserts is no shape"),
    (("tools/wz-verify/wz-verify/src/gates/sce_codegen_spawn_lint.rs", "cli"), "a FIXTURE shell file in that lint's selftest: the build of SCE's own `sce-codegen` it must not mistake for a spawn, the command `scripts/build-sce.sh` runs inside the vendored SCE workspace (the row of that script above), which this workspace's metadata cannot adjudicate"),
    (("scripts/run-ci.sh", "scouting-static"), concat!("a layer BANNER (`Layer C1k — car", "go test ... --features scouting-static`), which names the lane rather than issuing it")),
    (("scripts/run-ci.sh", "transport-multilink"), "prose quoting the demo-cfg-site clippy step, again without a `-p`"),
];

/// Package -> its features.
type Features = BTreeMap<String, BTreeSet<String>>;
/// Manifest directory (relative to the root) -> package, in cargo's order.
type Dirs = Vec<(String, String)>;

/// The features of each package of the workspace, and the directory of each, or the line
/// Python's `RuntimeError` carries.
fn metadata(cx: &Context, corpus: &Corpus) -> Result<(Features, Dirs), String> {
    let run = corpus
        .cargo_metadata("crates", &["--no-deps", "--format-version", "1"])
        .map_err(|e| e.to_string())?;
    if run.code != Some(0) {
        let head: String = run.stderr.chars().take(400).collect();
        return Err(format!("cargo metadata failed: {head}"));
    }
    let meta = pyjson::loads(&run.stdout, None).map_err(|e| e.to_string())?;
    let packages = meta.get("packages").and_then(Pj::as_list).unwrap_or(&[]);
    let mut feats = Features::new();
    let mut dirs = Dirs::new();
    let root = cx.root();
    let canonical = root.canonicalize().ok();
    for p in packages {
        let name = p.get("name").and_then(Pj::as_str).unwrap_or("").to_string();
        let features: BTreeSet<String> = p
            .get("features")
            .map(|f| f.keys().into_iter().map(str::to_string).collect())
            .unwrap_or_default();
        feats.insert(name.clone(), features);
        let manifest = Path::new(p.get("manifest_path").and_then(Pj::as_str).unwrap_or(""));
        let Some(dir) = manifest.parent() else {
            continue;
        };
        let relative = dir
            .strip_prefix(root)
            .ok()
            .or_else(|| canonical.as_deref().and_then(|c| dir.strip_prefix(c).ok()));
        if let Some(relative) = relative {
            let shown = relative.to_string_lossy().into_owned();
            let shown = if shown.is_empty() {
                ".".to_string()
            } else {
                shown
            };
            dirs.retain(|(d, _)| *d != shown);
            dirs.push((shown, name));
        }
    }
    Ok((feats, dirs))
}

/// The crate a file lives in, so a command with no `-p` still resolves.
fn owner<'d>(path: &str, dirs: &'d Dirs) -> Option<&'d str> {
    let mut best: Option<&(String, String)> = None;
    for entry in dirs {
        if path.starts_with(&format!("{}/", entry.0))
            && best.is_none_or(|b| entry.0.chars().count() > b.0.chars().count())
        {
            best = Some(entry);
        }
    }
    best.map(|b| b.1.as_str())
}

/// One site whose package was not resolved: (path, token, line).
type Unresolved = (String, String, usize);

/// (sites adjudicated, findings, unresolved sites), over `files` read by `read` (none for a path
/// that is no file, or not UTF-8).
fn scan(
    files: &[String],
    read: impl Fn(&str) -> Option<String>,
    feats: &Features,
    dirs: &Dirs,
) -> (usize, Vec<String>, Vec<Unresolved>) {
    let mut adjudicated = 0;
    let mut findings = Vec::new();
    let mut unresolved = Vec::new();
    for rel in files {
        // The verifier's sources (the gates' ports) read the tree: their
        // fixtures spell commands no lane runs, as the script's do.
        if rel.starts_with("docs/.atomic/") || rel.starts_with("tools/wz-verify/") {
            continue;
        }
        let Some(text) = read(rel) else {
            continue;
        };
        for m in CMD.finditer(&text) {
            let Some(fm) = FEAT.search(m.g(1)) else {
                continue;
            };
            let line = text[..m.start()].matches('\n').count() + 1;
            let pkg = match PKG.search(m.g(1)) {
                Some(pm) => Some(pm.g(1)),
                None => owner(rel, dirs),
            };
            let tokens: Vec<&str> = fm
                .g(1)
                .split(',')
                .map(|t| py::strip(t).trim_end_matches(['.', ',', ';', ':']))
                .filter(|t| !t.is_empty())
                .collect();
            let Some((pkg, features)) = pkg.and_then(|p| feats.get(p).map(|f| (p, f))) else {
                for t in tokens {
                    unresolved.push((rel.clone(), t.to_string(), line));
                }
                continue;
            };
            for t in tokens {
                if t.contains('/') {
                    continue;
                }
                adjudicated += 1;
                if !features.contains(t) {
                    findings.push(format!(
                        "{rel}:{line}: `cargo ... -p {pkg} --features {t}` names a feature \
                         `{pkg}` does not have. A command written down and not run is prose, and \
                         this is the one shape of it a derivation can adjudicate -- item 530's \
                         second measured case, where a rename was caught everywhere except the \
                         comments."
                    ));
                }
            }
        }
    }
    (adjudicated, findings, unresolved)
}

/// A file of the corpus as `read_text(encoding="utf-8")` reads it; none where Python skips it.
fn read_corpus(corpus: &Corpus, rel: &str) -> Option<String> {
    let bytes = corpus.file(rel)?.bytes().ok()?;
    std::str::from_utf8(bytes).ok().map(py::universal_newlines)
}

fn check(cx: &Context) -> Report {
    let corpus = match cx.corpus() {
        Ok(corpus) => corpus,
        Err(e) => return Report::refused(e.to_string()),
    };
    let (feats, dirs) = match metadata(cx, corpus) {
        Ok(found) => found,
        Err(e) => return Report::refused(format!("RuntimeError: {e}")),
    };
    let files: Vec<String> = corpus
        .entries()
        .iter()
        .filter(|(_, entry)| entry.is_blob())
        .map(|(path, _)| path.clone())
        .collect();
    let (adjudicated, mut findings, unresolved) =
        scan(&files, |rel| read_corpus(corpus, rel), &feats, &dirs);
    let mut report = Report::default();
    if adjudicated == 0 {
        report.out(
            "prose-features: FAIL -- no cargo command in this tree names a workspace feature, so \
             the arms below would report clean over an empty population",
        );
        report.code = 1;
        return report;
    }
    let declared: BTreeMap<(&str, &str), &str> = UNRESOLVED_DECLARED.iter().copied().collect();
    let seen: BTreeSet<(&str, &str)> = unresolved
        .iter()
        .map(|(rel, tok, _)| (rel.as_str(), tok.as_str()))
        .collect();
    for (rel, tok, line) in &unresolved {
        if !declared.contains_key(&(rel.as_str(), tok.as_str())) {
            findings.push(format!(
                "{rel}:{line}: `--features {tok}` on a command whose package this gate cannot \
                 resolve, and which is not declared. Unclassified is not a pass: give it a \
                 `-p <package>`, or declare it in `UNRESOLVED_DECLARED` with the reason it cannot \
                 be resolved."
            ));
        }
    }
    for (key, why) in &declared {
        if !seen.contains(key) {
            findings.push(format!(
                "{}: `--features {}` is declared unresolvable ({why}) and no longer occurs. A \
                 declaration that outlives its subject is a permission slip nobody re-reads; \
                 delete the entry.",
                key.0, key.1
            ));
        }
    }
    if !findings.is_empty() {
        report.out(format!(
            "prose-features: FAIL -- {} finding(s)",
            findings.len()
        ));
        for f in findings {
            report.out(format!("  {f}"));
        }
        report.code = 1;
        return report;
    }
    report.out(format!(
        "prose-features: {adjudicated} feature name(s) in written-down cargo commands all exist, \
         {} site(s) declared unresolvable and all still present",
        UNRESOLVED_DECLARED.len()
    ));
    report
}

// ---------------------------------------------------------------------------------------------
// The selftest.

/// The four fixture files, assembled so that no line of this file spells a command.
fn fixtures() -> Vec<(String, String)> {
    let (c, p, f) = (
        concat!("car", "go test"),
        "-p demo",
        concat!("--fea", "tures"),
    );
    vec![
        ("ok.sh".to_string(), format!("{c} {p} {f} alpha --quiet\n")),
        (
            "bad.sh".to_string(),
            format!("{c} {p} {f} nosuch --quiet\n"),
        ),
        (
            "dep.sh".to_string(),
            format!("{c} {p} {f} other/thing --quiet\n"),
        ),
        ("amb.sh".to_string(), format!("{c} {f} alpha --quiet\n")),
    ]
}

/// What the selftest finds wrong, as the line it prints, or none.
fn selftest_failure() -> Option<String> {
    let feats: Features = BTreeMap::from([(
        "demo".to_string(),
        BTreeSet::from(["alpha".to_string(), "beta".to_string()]),
    )]);
    let fixtures = fixtures();
    let files: Vec<String> = fixtures.iter().map(|(name, _)| name.clone()).collect();
    let read = |rel: &str| {
        fixtures
            .iter()
            .find(|(name, _)| name == rel)
            .map(|(_, text)| text.clone())
    };
    let (adjudicated, findings, unresolved) = scan(&files, read, &feats, &Dirs::new());
    if adjudicated != 2 {
        return Some(format!(
            "prose-features: SELFTEST FAIL -- the fixture offers two adjudicable names (`alpha` \
             and `nosuch`) and the scan adjudicated {adjudicated}; a dependency feature must be \
             skipped and an unresolvable one must not be counted"
        ));
    }
    if findings.len() != 1 || !findings[0].contains("nosuch") {
        let shown: Vec<String> = findings.iter().map(|f| crate::text::py_str(f)).collect();
        return Some(format!(
            "prose-features: SELFTEST FAIL -- expected exactly the `nosuch` finding and got [{}]",
            shown.join(", ")
        ));
    }
    let pairs: Vec<(&str, &str)> = unresolved
        .iter()
        .map(|(f, t, _)| (f.as_str(), t.as_str()))
        .collect();
    if pairs != [("amb.sh", "alpha")] {
        let shown: Vec<String> = unresolved
            .iter()
            .map(|(f, t, l)| {
                format!(
                    "({}, {}, {l})",
                    crate::text::py_str(f),
                    crate::text::py_str(t)
                )
            })
            .collect();
        return Some(format!(
            "prose-features: SELFTEST FAIL -- a command with no `-p` in a file belonging to no \
             crate must be reported unresolved, and the scan said [{}]",
            shown.join(", ")
        ));
    }
    None
}

fn selftest() -> Report {
    let mut report = Report::default();
    match selftest_failure() {
        Some(line) => {
            report.out(line);
            report.code = 1;
        }
        None => report.out(
            "prose-features: selftest OK -- catches an absent name, spares a real one, skips a \
             dependency feature, and refuses to guess a package",
        ),
    }
    report
}

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &ProseFeature;

/// The gate.
pub struct ProseFeature;

impl Gate for ProseFeature {
    fn python(&self) -> &'static str {
        "scripts/lib/prose_feature_gate.py"
    }

    fn wired(&self) -> bool {
        true
    }

    fn check(&self, cx: &Context) -> Report {
        check(cx)
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match argv {
            [one] if one == "--selftest" => selftest(),
            [one] if one == "--check" => check(cx),
            _ => {
                let mut report = Report::default();
                report.out("usage: prose_feature_gate.py --check | --selftest");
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
        assert_eq!(super::GATE.name(), "prose_feature_gate");
    }

    #[test]
    fn prose_feature_selftest_passes() {
        assert_eq!(selftest_failure(), None);
        assert_eq!(selftest().code, 0);
    }

    #[test]
    fn prose_feature_resolves_a_file_to_its_longest_crate_directory() {
        let dirs: Dirs = vec![
            ("crates/a".to_string(), "a".to_string()),
            ("crates/a/sub".to_string(), "sub".to_string()),
        ];
        assert_eq!(owner("crates/a/sub/src/x.rs", &dirs), Some("sub"));
        assert_eq!(owner("crates/a/src/x.rs", &dirs), Some("a"));
        assert_eq!(owner("crates/ab/src/x.rs", &dirs), None);
    }

    #[test]
    fn prose_feature_leaves_the_ledger_and_the_verifier_out() {
        let line = format!(
            "{} -p demo {} nosuch\n",
            concat!("car", "go test"),
            concat!("--fea", "tures")
        );
        let feats: Features = BTreeMap::from([("demo".to_string(), BTreeSet::new())]);
        let files = vec![
            "docs/.atomic/x.json".to_string(),
            "tools/wz-verify/wz-verify/src/gates/x.rs".to_string(),
        ];
        let (n, findings, _) = scan(&files, |_| Some(line.clone()), &feats, &Dirs::new());
        assert_eq!((n, findings.len()), (0, 0));
    }

    #[test]
    fn prose_feature_answers_a_wrong_argument_with_its_usage() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let report = ProseFeature.main(&cx, &["--x".to_string()]);
        assert_eq!(report.code, 2);
        assert_eq!(
            report.stdout,
            "usage: prose_feature_gate.py --check | --selftest\n"
        );
    }
}
