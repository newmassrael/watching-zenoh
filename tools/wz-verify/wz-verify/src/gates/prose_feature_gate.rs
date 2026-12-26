// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `prose-features`: a cargo command written down in this tree names features that exist.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh prose_feature_gate
//! --check`. It is the port of the script of the same name, whose output it gave byte for byte;
//! that script is deleted, and the rule is this file's. The package features are read from
//! `cargo metadata --no-deps` in `crates/`, through the corpus's run of it.
//!
//! # The rule
//!
//! A renamed feature is caught at every site the build loads, by rustc at a cfg and by cargo in
//! a manifest, and at none it does not, such as a comment or a document that spells a cargo
//! command. A cargo invocation is a form prose already uses, so each one written in a tracked
//! file has its package resolved and every feature it names judged against `cargo metadata`. A
//! form is judged rather than a name banned: prose that describes a rename by quoting the old
//! name is no finding. The frozen ledger (`docs/.atomic/`) is outside the population, since an
//! entry that quotes a name retired after it was written is correct and stays. A claim about the
//! dependency graph in free prose has no form to judge and is not covered. The scan reads this
//! file too, so it holds no false example: the selftest assembles its fixtures.
//!
//! Deliberate differences:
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
use wz_corpus::trace::LOCATION;
use wz_corpus::{py, Corpus};

use crate::gate::{Context, Found, Gate, Moved, Origin, Reads, Report};

use super::no_heap_ratchet_gate::pyjson::{self, Pj};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: true,
    paths: &[""],
    env: &[],
    outside: &["the location of the tree"],
};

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
    (("scripts/build-sce.sh", "cli"), "builds SCE's own `sce-codegen` after it enters the SCE checkout (`scripts/build-sce.sh` @ `cd \"$SCE_DIR\"`), so the package is a vendored foreign crate and this workspace's metadata cannot adjudicate its features"),
    (("scripts/kit-lane.sh", "get"), "builds `deploy/host-slot-node/`, the asking image's responder, which is a standalone workspace of its own (`deploy/host-slot-node/Cargo.toml` @ `[workspace]`) outside `crates/`, so this workspace's metadata cannot adjudicate its features; its `get` feature is the one that node's own `--get` needs"),
    (("scripts/run-ci.sh", "tls"), "Layer Z builds `deploy/host-slot-node/` with `tls` for the fixed-memory secure-channel witness; that image is a standalone workspace of its own (`deploy/host-slot-node/Cargo.toml` @ `[workspace]`) outside `crates/`, the shape of the kit-lane row above, so this workspace's metadata cannot adjudicate its features"),
    (("scripts/run-ci.sh", "declared"), "Layer C1st builds `deploy/host-slot-node/`'s `declared-node` from the tracked generated constants of a node declaration; that image is a standalone workspace of its own (`deploy/host-slot-node/Cargo.toml` @ `[workspace]`) outside `crates/`, the shape of the rows above, so this workspace's metadata cannot adjudicate its features"),
    (("scripts/run-ci.sh", "control"), "Layer C2 lints `deploy/host-slot-node/` in the forms of its declared nodes; the same standalone workspace as the `declared` row above"),
    (("scripts/run-ci.sh", "listen"), "Layer C2 lints `deploy/host-slot-node/` in the forms of its declared nodes; the same standalone workspace as the `declared` row above"),
    (("scripts/run-ci.sh", "listen-tls"), "Layer C2 lints `deploy/host-slot-node/` in the forms of its declared nodes; the same standalone workspace as the `declared` row above"),
    (("scripts/run-ci.sh", "token"), "Layer C2 lints `deploy/host-slot-node/` in the forms of its declared nodes; the same standalone workspace as the `declared` row above"),
    (("scripts/run-ci.sh", "verbs"), "Layer C2 lints `deploy/host-slot-node/` in the forms of its declared nodes; the same standalone workspace as the `declared` row above"),
    (("scripts/lib/lane_digest.py", "x"), concat!("a FIXTURE string in that script's `--selftest` that its car", "go-call reader parses, naming an invented package (`a`) and feature, its own test input rather than a command anyone runs")),
    (("scripts/lib/preflight_shapes.py", "a"), "a FIXTURE lane script in that module's `--selftest` and the shapes it expects read from it, invented package `wz-a`"),
    (("scripts/lib/preflight_shapes.py", "b"), "the same fixture, the second invented feature of `wz-a`"),
    (("scripts/lib/preflight_shapes.py", "x"), "the same fixture, a set of two invented features of `wz-a` read as one shape"),
    (("scripts/lib/preflight_shapes.py", "y"), "the same fixture, the second feature of that set"),
    (("scripts/lib/preflight_shapes.py", "q"), "the same fixture, a build of `wz-a` with a test file stating another feature"),
    (("scripts/lib/preflight_shapes.py", "both"), "the same fixture's build that its lane refuses to see succeed, of an invented package named wz-refused, which the selftest asserts is no shape"),
    (("scripts/run-ci.sh", "scouting-static"), concat!("a layer BANNER (`scripts/run-ci.sh` @ `Layer C1k — car", "go test ... --features scouting-static`), which names the lane rather than issuing it")),
    (("scripts/run-ci.sh", "transport-multilink"), "prose quoting the demo-cfg-site clippy step, again without a `-p`"),
    (("scripts/lib/form_coverage_gate.py", "a"), "a FIXTURE call in that module's `--selftest`: the build of an invented package `both`'s consumer shape, read from a manifest the selftest writes in memory"),
    (("scripts/lib/form_coverage_gate.py", "fast"), "the same selftest's invented package `lib` and the `fast` feature its declared consumer shape names, in the build the selftest expects a finding to quote"),
];

/// Package -> its features.
type Features = BTreeMap<String, BTreeSet<String>>;
/// Manifest directory (relative to the root) -> package, in cargo's order.
type Dirs = Vec<(String, String)>;

/// The features of each package of the workspace, and the directory of each, or the line
/// Python's `RuntimeError` carries.
fn metadata(cx: &Context, corpus: &Corpus) -> Result<(Features, Dirs), String> {
    let run = corpus
        .cargo_metadata("", &["--no-deps", "--format-version", "1"])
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
    let canonical = cx.tracer().outside(LOCATION).canonicalize(root).ok();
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

/// [`metadata`] of a tree cargo cannot run in, a commit not made yet: what its manifests state.
fn stated(corpus: &Corpus) -> Result<(Features, Dirs), String> {
    const WORKSPACE: &str = "Cargo.toml";
    let manifest = |path: &str| {
        corpus
            .toml(path)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("no manifest {path}"))
    };
    let members = manifest(WORKSPACE)?
        .get("workspace")
        .and_then(|w| w.get("members")?.as_array())
        .ok_or_else(|| format!("{WORKSPACE} names no members"))?;
    let mut feats = Features::new();
    let mut dirs = Dirs::new();
    for member in members {
        let dir = member.as_str().unwrap_or("").to_string();
        let table = manifest(&format!("{dir}/Cargo.toml"))?;
        let name = table
            .get("package")
            .and_then(|p| p.get("name")?.as_str())
            .ok_or_else(|| format!("{dir}/Cargo.toml names no package"))?
            .to_string();
        feats.insert(name.clone(), features_of(table));
        dirs.push((dir, name));
    }
    Ok((feats, dirs))
}

/// The features of a manifest as cargo counts them: those it states, and each optional
/// dependency no feature names as `dep:<name>`.
fn features_of(manifest: &toml::Table) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut taken = BTreeSet::new();
    for (name, uses) in manifest
        .get("features")
        .and_then(toml::Value::as_table)
        .into_iter()
        .flatten()
    {
        out.insert(name.clone());
        let uses = uses.as_array().into_iter().flatten();
        taken.extend(uses.filter_map(|u| u.as_str()?.strip_prefix("dep:")));
    }
    let targets = manifest
        .get("target")
        .and_then(toml::Value::as_table)
        .into_iter()
        .flatten()
        .filter_map(|(_, target)| target.as_table());
    for table in std::iter::once(manifest).chain(targets) {
        for kind in ["dependencies", "build-dependencies"] {
            let deps = table.get(kind).and_then(toml::Value::as_table);
            for (name, dep) in deps.into_iter().flatten() {
                let optional = dep.get("optional").and_then(toml::Value::as_bool);
                if optional == Some(true) && !taken.contains(name.as_str()) {
                    out.insert(name.clone());
                }
            }
        }
    }
    out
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

/// Whether the scan reads `path`: not the frozen ledger, nor the verifier's sources (the gates'
/// ports), whose fixtures spell commands no lane runs, as the script's did.
fn is_read(path: &str) -> bool {
    !path.starts_with("docs/.atomic/") && !path.starts_with("tools/wz-verify/")
}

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
        if !is_read(rel) {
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
    hold_declared(&mut findings, &unresolved, |_| true);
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

/// The sites no package was resolved for against `UNRESOLVED_DECLARED`, both ways, of the files
/// `asks` names.
fn hold_declared(
    findings: &mut Vec<String>,
    unresolved: &[Unresolved],
    asks: impl Fn(&str) -> bool,
) {
    let declared: BTreeMap<(&str, &str), &str> = UNRESOLVED_DECLARED
        .iter()
        .copied()
        .filter(|((rel, _), _)| asks(rel))
        .collect();
    let seen: BTreeSet<(&str, &str)> = unresolved
        .iter()
        .map(|(rel, tok, _)| (rel.as_str(), tok.as_str()))
        .collect();
    for (rel, tok, line) in unresolved {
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
}

/// What the files `moved` names say of the packages `corpus` states. A command of a file that did
/// not move is not read again where a manifest did: the whole scan is Layer C0's.
fn changed(corpus: &Corpus, moved: &BTreeSet<String>) -> Result<Vec<Found>, String> {
    let (feats, dirs) = stated(corpus)?;
    let files: Vec<String> = moved.iter().cloned().collect();
    let (_, mut findings, unresolved) = scan(&files, |rel| read_corpus(corpus, rel), &feats, &dirs);
    hold_declared(&mut findings, &unresolved, |rel| moved.contains(rel));
    Ok(findings.into_iter().map(Found::at_line).collect())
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
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify prose_feature_gate")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn check(&self, cx: &Context) -> Report {
        check(cx)
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    fn change(&self, tree: &Corpus, moved: &Moved) -> Option<Result<Vec<Found>, String>> {
        let asked = moved.paths.iter().any(|path| is_read(path));
        asked.then(|| changed(tree, &moved.paths))
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match argv {
            [one] if one == "--selftest" => selftest(),
            [one] if one == "--check" => check(cx),
            _ => {
                let mut report = Report::default();
                report.out("usage: wz-verify prose_feature_gate --check | --selftest");
                report.code = 2;
                report
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::change;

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
    fn prose_feature_reads_the_features_cargo_counts_off_a_manifest() {
        let manifest: toml::Table = "[package]\nname = \"a\"\n[features]\nstd = [\"dep:taken\"]\n\
            [dependencies]\ntaken = { version = \"1\", optional = true }\n\
            plain = \"1\"\nfree = { version = \"1\", optional = true }\n\
            [target.'cfg(unix)'.dependencies]\nunixy = { version = \"1\", optional = true }\n"
            .parse()
            .unwrap();
        let features: Vec<String> = features_of(&manifest).into_iter().collect();
        assert_eq!(features, ["free", "std", "unixy"]);
    }

    /// The hook has no checkout of the commit to ask cargo in, so its reading of the manifests is
    /// held to cargo's over this workspace.
    #[test]
    fn prose_feature_reads_this_workspaces_manifests_as_cargo_does() {
        let cx = Context::new(crate::gate::this_repository());
        let corpus = cx.corpus().unwrap();
        let (feats, mut dirs) = stated(corpus).unwrap();
        let (cargo_feats, mut cargo_dirs) = metadata(&cx, corpus).unwrap();
        assert_eq!(feats, cargo_feats);
        dirs.sort();
        cargo_dirs.sort();
        assert_eq!(dirs, cargo_dirs);
    }

    #[test]
    fn prose_feature_answers_a_wrong_argument_with_its_usage() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let report = ProseFeature.main(&cx, &["--x".to_string()]);
        assert_eq!(report.code, 2);
        assert_eq!(
            report.stdout,
            "usage: wz-verify prose_feature_gate --check | --selftest\n"
        );
    }

    #[test]
    fn change_refuses_a_command_that_names_no_feature() {
        let (fx, first) = change::repository();
        let says =
            |feature: &str| format!("Run cargo test -p wz-capi-demo --features {feature} here.\n");
        let second = fx.commit(&[("docs/run.md", Some(&says("gone")))], &[]);
        let report = change::judged(GATE, &fx, &second, &[&first]);
        assert_eq!(report.code, 1, "{}", report.stdout);
        let said = change::untimed(&report.stderr);
        assert_eq!(
            said[0],
            "change: prose_feature_gate: FAIL -- 1 finding(s) no parent of this change has"
        );
        assert!(said[1].starts_with("  - docs/run.md:1: "), "{said:?}");
        // Red when the command a parent holds is laid on an edit that only moves its line.
        let third = fx.commit(
            &[("docs/run.md", Some(&format!("First.\n{}", says("gone"))))],
            &[],
        );
        assert_eq!(change::judged(GATE, &fx, &third, &[&second]).code, 0);
        let fourth = fx.commit(&[("docs/run.md", Some(&says("std")))], &[]);
        assert_eq!(change::judged(GATE, &fx, &fourth, &[&first]).code, 0);
    }
}
