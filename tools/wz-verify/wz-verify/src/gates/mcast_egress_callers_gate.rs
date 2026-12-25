// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `mcast-egress-callers`: who can attach a multicast egress group, and under which feature.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! mcast_egress_callers_gate`. It is the port of the script of the same name, whose output it gave
//! byte for byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! Who can attach a multicast egress group, and under which feature, is graded, because a residual
//! of the `router-multicast-faces` atom was withdrawn on that partition. The population is every
//! call of `attach_mcast_group` in a `.rs` file of the tree, and its definition, read in the code
//! alone (a call spelled in a literal, as this port's own fixtures spell them, is data): a
//! production call must be under `router-multicast-faces` or under a feature of its own crate that turns it on
//! (read from `cargo metadata`, by closure), and the definition must be declared behind the atom.
//! The entry point is watched rather than the whole plane, which unit tests exercise under
//! `transport-multicast` alone.
//!
//! # Differences from the script
//! 1. The population is the corpus's `.rs` files, where the script lists `git ls-files '*.rs'`:
//!    a corpus that holds untracked files reads them too. Files are visited in byte order of
//!    their paths, as git lists them.
//! 2. The parent a module declaration is read from is a corpus file, where the script reads the
//!    disk (an untracked parent counts only in the script). A file at the root of the tree has
//!    no parent directory to look in; the script dies on it (`with_suffix` of an empty name).
//! 3. A package's directory is its manifest's, relative to the root by text, where the script
//!    resolves symlinks on both sides.
//! 4. An input error the script reports with a Python exception's text (a cargo that cannot be
//!    started, its output not JSON, a file not readable) carries the corpus's own text here; a
//!    cargo that exits non-zero is reported in `CalledProcessError`'s words.
//! 5. A file that is not UTF-8 is read with replacement in both; a parent that is not UTF-8 is
//!    skipped by the script and read with replacement here.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use wz_corpus::py::{splitlines, J};
use wz_corpus::pyre::{self, Re};
use wz_corpus::trace::LOCATION;
use wz_corpus::{strip, Corpus, Literals};

use crate::gate::{Context, Gate, Origin, Reads, Report};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: true,
    paths: &[""],
    env: &[],
    outside: &["the location of the tree"],
};

/// What a run of the selftest alone reads (`Gate::selftest_reads`), as its run over this
/// repository traces it.
pub const SELFTEST_READS: Reads = Reads {
    graph: false,
    paths: &[],
    env: &[],
    outside: &[],
};

const ENTRY_POINT: &str = "attach_mcast_group";
const ATOM_FEATURE: &str = "router-multicast-faces";
const BROAD_FEATURE: &str = "transport-multicast";

const TAG: &str = "  mcast-egress-callers:";

static CALL: LazyLock<Re> =
    LazyLock::new(|| Re::new(&format!(r"\b{ENTRY_POINT}\s*\("), pyre::NONE));
static DEF: LazyLock<Re> =
    LazyLock::new(|| Re::new(&format!(r"\bfn\s+{ENTRY_POINT}\b"), pyre::NONE));
static TEST_ATTR: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^\s*#\[(?:tokio::)?test\b", pyre::NONE));
static CFG_TEST: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\s*#\[cfg\(test\)\]", pyre::NONE));
static CFG: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\s*#!?\[cfg\((.*)\)\]\s*$", pyre::NONE));
static ATTR_OR_DOC: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^\s*(?:#!?\[|///|//!|//|$)", pyre::NONE));
static COMMENT: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\s*(?://|/\*|\*)", pyre::NONE));
static STRING_LITERAL: LazyLock<Re> = LazyLock::new(|| Re::new(r#""(?:\\.|[^"\\])*""#, pyre::NONE));
static CHAR_LITERAL: LazyLock<Re> = LazyLock::new(|| Re::new(r"'(?:\\.|[^'\\])'", pyre::NONE));

/// The names, in one crate's `[features]`, that turn the atom on: the closure.
fn atom_features(features: &[(String, Vec<String>)]) -> BTreeSet<String> {
    let mut names = BTreeSet::from([ATOM_FEATURE.to_string()]);
    let mut changed = true;
    while changed {
        changed = false;
        for (feature, members) in features {
            if names.contains(feature) {
                continue;
            }
            if members
                .iter()
                .any(|m| names.contains(m.rsplit('/').next().unwrap_or(m)))
            {
                names.insert(feature.clone());
                changed = true;
            }
        }
    }
    names
}

/// Package directory (relative to the root) -> its `[features]`, from cargo's own metadata.
type Packages = Vec<(String, Vec<(String, Vec<String>)>)>;

fn workspace_features(corpus: &Corpus) -> Result<Packages, String> {
    let args = ["--no-deps", "--format-version", "1"];
    let run = corpus
        .cargo_metadata("", &args)
        .map_err(|e| format!("cargo metadata cannot list the packages ({e})"))?;
    if run.code != Some(0) {
        let status = run
            .code
            .map_or_else(|| "a signal".to_string(), |c| c.to_string());
        return Err(format!(
            "cargo metadata cannot list the packages (Command '['cargo', 'metadata', \
             '--no-deps', '--format-version', '1']' returned non-zero exit status {status}.)"
        ));
    }
    let metadata = run
        .json()
        .map_err(|e| format!("cargo metadata cannot list the packages ({e})"))?;
    let metadata = J::from_serde(metadata);
    let mut roots: Vec<String> = Vec::new();
    if let Some(root) = corpus.root() {
        roots.push(format!("{}/", root.display()));
        if let Ok(real) = corpus.tracer().outside(LOCATION).canonicalize(root) {
            roots.push(format!("{}/", real.display()));
        }
    }
    let mut packages = Packages::new();
    if let Some(J::List(items)) = metadata.get("packages") {
        for package in items {
            let Some(manifest) = package.get("manifest_path").and_then(J::as_str) else {
                continue;
            };
            let Some(relative) = roots
                .iter()
                .find_map(|root| manifest.strip_prefix(root.as_str()))
            else {
                continue;
            };
            let dir = relative.rsplit_once('/').map_or("", |(dir, _)| dir);
            let features = match package.get("features") {
                Some(J::Dict(items)) => items
                    .iter()
                    .map(|(name, members)| {
                        let members = match members {
                            J::List(m) => m
                                .iter()
                                .filter_map(|x| x.as_str().map(str::to_string))
                                .collect(),
                            _ => Vec::new(),
                        };
                        (name.clone(), members)
                    })
                    .collect(),
                _ => Vec::new(),
            };
            packages.push((dir.to_string(), features));
        }
    }
    Ok(packages)
}

/// `atom_features` of the crate that owns the file `rel`.
fn crate_atom_features(rel: &str, packages: &Packages) -> BTreeSet<String> {
    let mut directory = rel.rsplit_once('/').map_or("", |(dir, _)| dir);
    loop {
        if let Some((_, features)) = packages.iter().find(|(dir, _)| dir == directory) {
            return atom_features(features);
        }
        if directory.is_empty() {
            return BTreeSet::from([ATOM_FEATURE.to_string()]);
        }
        directory = directory.rsplit_once('/').map_or("", |(dir, _)| dir);
    }
}

const MOD_ROOTS: [&str; 2] = ["lib", "main"];

/// `(parent, name)` of a posix path; the parent of a bare name is `""`.
fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}

/// `PurePosixPath.stem`.
fn stem(name: &str) -> &str {
    match name.rfind('.') {
        Some(i) if i > 0 && i < name.len() - 1 => &name[..i],
        _ => name,
    }
}

fn joined(directory: &str, name: &str) -> String {
    if directory.is_empty() {
        name.to_string()
    } else {
        format!("{directory}/{name}")
    }
}

/// `directory.with_suffix(".rs")`; none for the root, which has no name.
fn with_rs_suffix(directory: &str) -> Option<String> {
    let (parent, name) = split(directory);
    if name.is_empty() {
        return None;
    }
    Some(joined(parent, &format!("{}.rs", stem(name))))
}

/// The `#[cfg]` bodies written against `mod <stem>;` in the files that declare `rel`, up to a
/// crate root.
fn declared_cfgs(corpus: &Corpus, rel: &str) -> Vec<String> {
    let mut cfgs: Vec<String> = Vec::new();
    let mut path = rel.to_string();
    loop {
        let (parent, name) = split(&path);
        if MOD_ROOTS.contains(&stem(name)) {
            break;
        }
        let (module, directory) = if stem(name) == "mod" {
            let (grand, dir_name) = split(parent);
            (dir_name.to_string(), grand.to_string())
        } else {
            (stem(name).to_string(), parent.to_string())
        };
        let decl = Re::new(
            &format!(
                r"^\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+{}\s*;",
                pyre::escape(&module)
            ),
            pyre::NONE,
        );
        let Some(sibling) = with_rs_suffix(&directory) else {
            break;
        };
        let candidates = [
            sibling,
            joined(&directory, "mod.rs"),
            joined(&directory, "lib.rs"),
            joined(&directory, "main.rs"),
        ];
        let mut found: Option<String> = None;
        for candidate in candidates {
            let Some(text) = corpus.text(&candidate).ok().flatten() else {
                continue;
            };
            let lines = splitlines(text);
            if let Some(i) = lines.iter().position(|line| decl.match_(line).is_some()) {
                cfgs.extend(attrs_above(&lines, i).0);
                found = Some(candidate);
                break;
            }
        }
        match found {
            Some(next) => path = next,
            None => break,
        }
    }
    cfgs
}

/// Whether one of the `#[cfg]` bodies names a feature of `names`.
fn gated_by(cfgs: &[String], names: &BTreeSet<String>) -> bool {
    let joined = cfgs.join(" ");
    names
        .iter()
        .any(|name| joined.contains(&format!("\"{name}\"")))
}

/// `(cfg bodies, is a test)` from the attributes contiguous above `idx`.
fn attrs_above(lines: &[&str], idx: usize) -> (Vec<String>, bool) {
    let mut cfgs = Vec::new();
    let mut is_test = false;
    for line in lines[..idx].iter().rev() {
        if ATTR_OR_DOC.match_(line).is_none() {
            break;
        }
        if TEST_ATTR.match_(line).is_some() || CFG_TEST.match_(line).is_some() {
            is_test = true;
        }
        if let Some(m) = CFG.match_(line) {
            cfgs.push(m.g(1).to_string());
        }
    }
    (cfgs, is_test)
}

/// Brace delta for `line`, ignoring braces in line comments and char/str literals.
fn depth_delta(line: &str) -> i64 {
    let body = line.split("//").next().unwrap_or_default();
    let body = STRING_LITERAL.sub_str(body, "\"\"");
    let body = CHAR_LITERAL.sub_str(&body, "''");
    body.matches('{').count() as i64 - body.matches('}').count() as i64
}

/// Bracket delta of a line of code, of `(` and `[` alone.
fn bracket_delta(code: &str) -> i64 {
    let count = |set: [char; 2]| code.matches(set).count() as i64;
    count(['(', '[']) - count([')', ']'])
}

/// Where one site is: a call from a test or production, or the definition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scope {
    Test,
    Prod,
    Def,
}

/// `(line, scope, cfg bodies)` for each call to the entry point, and its definition.
///
/// Attributes are read from the text as written, since a `#[cfg]` names its feature in a string;
/// a call, a definition and a brace from the code with its comments and literal bodies blanked.
/// Lines are counted at `\n`, as rustc counts them, so the two readings stay on one line.
///
/// An attribute holds for its whole item, whose brace may open on a later line than the one below
/// the attribute (`#[cfg(..)] let (a, b) =` and then `if let Some(x) = y {`): it is carried until
/// that brace opens or the item ends, at a `;` or `,` outside every bracket the item opened.
fn call_sites(rel: &str, text: &str) -> Vec<(usize, Scope, Vec<String>)> {
    let lines: Vec<&str> = text.split('\n').collect();
    let blanked = strip(text, Literals::Blank);
    let code: Vec<&str> = blanked.split('\n').collect();
    let file_cfgs: Vec<String> = lines
        .iter()
        .take(80)
        .filter(|line| {
            line.trim_start_matches(wz_corpus::py::is_space)
                .starts_with("#![")
        })
        .filter_map(|line| CFG.match_(line).map(|m| m.g(1).to_string()))
        .collect();
    let mut stack: Vec<(i64, Vec<String>, bool)> = Vec::new();
    // The attributes of an item no brace of has opened yet, and the brackets it holds open.
    let mut carried: Option<(Vec<String>, bool, i64)> = None;
    let mut depth: i64 = 0;
    let mut out = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let (mut own_cfgs, mut own_test) = attrs_above(&lines, i);
        let delta = depth_delta(code[i]);
        let commented = COMMENT.match_(line).is_some();
        if ATTR_OR_DOC.match_(line).is_none() {
            let open = match carried.take() {
                Some((cfgs, test, open)) if own_cfgs.is_empty() && !own_test => {
                    (own_cfgs, own_test) = (cfgs, test);
                    open
                }
                _ => 0,
            };
            let open = open + bracket_delta(code[i]);
            let ends = open <= 0 && code[i].trim_end().ends_with([';', ',']);
            if (!own_cfgs.is_empty() || own_test) && delta == 0 && !ends {
                carried = Some((own_cfgs.clone(), own_test, open));
            }
        }
        if (!own_cfgs.is_empty() || own_test) && delta > 0 && !commented {
            stack.push((depth + delta, own_cfgs.clone(), own_test));
        }
        let defines = DEF.search(code[i]).is_some();
        if CALL.search(code[i]).is_some() && !commented && !defines {
            let mut cfgs = file_cfgs.clone();
            cfgs.extend(own_cfgs);
            let mut is_test = own_test || rel.contains("/tests/");
            for (_, s_cfgs, s_test) in &stack {
                cfgs.extend(s_cfgs.iter().cloned());
                is_test = is_test || *s_test;
            }
            let scope = if is_test { Scope::Test } else { Scope::Prod };
            out.push((i + 1, scope, cfgs));
        } else if defines && !commented {
            let mut cfgs = file_cfgs.clone();
            cfgs.extend(own_cfgs);
            for (_, s_cfgs, _) in &stack {
                cfgs.extend(s_cfgs.iter().cloned());
            }
            out.push((i + 1, Scope::Def, cfgs));
        }
        depth += delta;
        while stack.last().is_some_and(|(at, _, _)| depth < *at) {
            stack.pop();
        }
    }
    out
}

/// What the audit finds over the tree.
struct Audit {
    findings: Vec<String>,
    egress_only: Vec<String>,
    prod: Vec<String>,
}

fn audit(corpus: &Corpus) -> Result<Audit, String> {
    let mut findings = Vec::new();
    let mut egress_only = Vec::new();
    let mut prod = Vec::new();
    let mut defs: Vec<(String, String)> = Vec::new();
    let mut population = 0usize;
    let packages = workspace_features(corpus)?;

    let mut paths: Vec<&str> = corpus
        .files()
        .iter()
        .map(|f| f.path())
        .filter(|p| p.ends_with(".rs"))
        .collect();
    paths.sort_unstable();
    for rel in paths {
        let text = corpus
            .text(rel)
            .map_err(|e| format!("{rel} is not readable ({e})"))?
            .unwrap_or_default();
        if !text.contains(ENTRY_POINT) {
            continue;
        }
        let atom_names = crate_atom_features(rel, &packages);
        let declared = declared_cfgs(corpus, rel);
        for (line, scope, cfgs) in call_sites(rel, text) {
            population += 1;
            let site = format!("{rel}:{line}");
            let mut cfgs = cfgs;
            cfgs.extend(declared.iter().cloned());
            let joined = cfgs.join(" ");
            match scope {
                Scope::Prod => {
                    if !gated_by(&cfgs, &atom_names) {
                        findings.push(format!(
                            "{site} attaches a multicast egress group from PRODUCTION without \
                             `{ATOM_FEATURE}`. R2343 withdrew that atom's mis-scoped-gate residual \
                             on the measurement that no such caller exists; one does now, so the \
                             residual needs re-reading"
                        ));
                    }
                    prod.push(site);
                }
                Scope::Def => defs.push((site, joined)),
                Scope::Test => {
                    if joined.contains(BROAD_FEATURE) && !gated_by(&cfgs, &atom_names) {
                        egress_only.push(site);
                    }
                }
            }
        }
    }

    if population == 0 {
        return Err(format!(
            "no call to `{ENTRY_POINT}` anywhere in the tracked tree. It was renamed or removed, \
             and a scan that located nothing would report green about a plane it never found"
        ));
    }
    if defs.is_empty() {
        return Err(format!(
            "no definition of `{ENTRY_POINT}` in the tracked tree, so the gate cannot say where \
             the plane is gated; a scan that found the calls but not the declaration would grade \
             a question it never located"
        ));
    }
    for (site, joined) in &defs {
        if !joined.contains(ATOM_FEATURE) {
            findings.push(format!(
                "{site} declares `{ENTRY_POINT}` without `{ATOM_FEATURE}`, so the egress plane \
                 is reachable with the atom off. That is the residual R2343 recorded and \
                 `d7cd078f` closed by re-gating; a build with the atom off must not carry the \
                 attach point"
            ));
        }
    }
    Ok(Audit {
        findings,
        egress_only,
        prod,
    })
}

fn run(corpus: &Corpus, verbose: bool) -> Report {
    let mut report = Report::default();
    let found = match audit(corpus) {
        Ok(found) => found,
        Err(error) => {
            report.out(format!("{TAG} INPUT -- {error}"));
            report.code = 2;
            return report;
        }
    };
    if !found.findings.is_empty() {
        for line in &found.findings {
            report.out(format!("{TAG} FAIL -- {line}"));
        }
        report.code = 1;
        return report;
    }
    report.out(format!(
        "{TAG} {} production attach(es), all under `{ATOM_FEATURE}`; the entry point is DECLARED \
         behind `{ATOM_FEATURE}`, so a build with the atom off cannot reach the plane at all ({} \
         test attach(es) with `{BROAD_FEATURE}` alone, which the re-gating made structurally \
         impossible rather than merely absent)",
        found.prod.len(),
        found.egress_only.len()
    ));
    if verbose {
        for site in &found.prod {
            report.out(format!("    prod         {site}"));
        }
        for site in &found.egress_only {
            report.out(format!("    egress-only  {site}"));
        }
    }
    report
}

// ---- the selftest ----------------------------------------------------------------------------

/// The scope of each site, and whether its cfgs are the broad feature without the atom.
fn classify(rel: &str, src: &str) -> Vec<(Scope, bool)> {
    call_sites(rel, src)
        .into_iter()
        .map(|(_, scope, cfgs)| {
            let joined = cfgs.join(" ");
            (
                scope,
                joined.contains(BROAD_FEATURE) && !joined.contains(ATOM_FEATURE),
            )
        })
        .collect()
}

fn scope_name(scope: Scope) -> &'static str {
    match scope {
        Scope::Test => "test",
        Scope::Prod => "prod",
        Scope::Def => "def",
    }
}

fn py_bool(value: bool) -> &'static str {
    if value {
        "True"
    } else {
        "False"
    }
}

fn show_classified(sites: &[(Scope, bool)]) -> String {
    let items: Vec<String> = sites
        .iter()
        .map(|(scope, broad)| format!("('{}', {})", scope_name(*scope), py_bool(*broad)))
        .collect();
    format!("[{}]", items.join(", "))
}

fn show_cfgs(cfgs: &[String]) -> String {
    crate::text::py_str_list(cfgs)
}

fn show_sites(sites: &[(usize, Scope, Vec<String>)]) -> String {
    let items: Vec<String> = sites
        .iter()
        .map(|(line, scope, cfgs)| {
            format!("({line}, '{}', {})", scope_name(*scope), show_cfgs(cfgs))
        })
        .collect();
    format!("[{}]", items.join(", "))
}

/// The sites a fixture expects: each one's scope and whether it is egress-only coverage.
type Sites = &'static [(Scope, bool)];

/// The classifier's fixtures: label, file, source, the sites expected.
const CLASSIFY: &[(&str, &str, &str, Sites)] = &[
    (
        "a broad-feature unit test is egress-only coverage",
        "crates/x/src/a.rs",
        "#[cfg(feature = \"transport-multicast\")]\n#[test]\nfn t() {\n    fwd.attach_mcast_group(tx);\n}\n",
        &[(Scope::Test, true)],
    ),
    (
        "an atom-gated test is not egress-only coverage",
        "crates/x/src/a.rs",
        "#[cfg(feature = \"transport-multicast\")]\n#[cfg(feature = \"router-multicast-faces\")]\n#[test]\nfn t() {\n    fwd.attach_mcast_group(tx);\n}\n",
        &[(Scope::Test, false)],
    ),
    (
        "an atom-gated production call is production",
        "crates/x/src/a.rs",
        "#[cfg(feature = \"router-multicast-faces\")]\nfn run() {\n    forwarder.attach_mcast_group(tx);\n}\n",
        &[(Scope::Prod, false)],
    ),
    (
        "a broad-only production call is production and ungated by the atom",
        "crates/x/src/a.rs",
        "#[cfg(feature = \"transport-multicast\")]\nfn run() {\n    forwarder.attach_mcast_group(tx);\n}\n",
        &[(Scope::Prod, true)],
    ),
    (
        "a tests/ file inherits its own inner cfg",
        "crates/x/tests/e2e.rs",
        "#![cfg(feature = \"transport-multicast\")]\nfn body() {\n    fwd.attach_mcast_group(tx);\n}\n",
        &[(Scope::Test, true)],
    ),
    (
        "a cfg written against the CALL is read",
        "crates/x/src/a.rs",
        "fn run() {\n    #[cfg(feature = \"router-multicast-faces\")]\n    self.attach_mcast_group(tx);\n}\n",
        &[(Scope::Prod, false)],
    ),
    (
        "a closed sibling's cfg does not leak onto a later call",
        "crates/x/src/a.rs",
        "#[cfg(feature = \"router-multicast-faces\")]\nfn other() {\n    noop();\n}\n\n#[cfg(feature = \"transport-multicast\")]\nfn run() {\n    forwarder.attach_mcast_group(tx);\n}\n",
        &[(Scope::Prod, true)],
    ),
    (
        "a cfg of a statement whose brace opens on a later line is read",
        "crates/x/src/a.rs",
        "#[cfg(feature = \"transport-multicast\")]\nfn run() {\n    #[cfg(feature = \"router-multicast-faces\")]\n    let (a, b) =\n        if let Some(group) = asked {\n            fwd.attach_mcast_group(tx);\n            (1, 2)\n        } else {\n            (0, 0)\n        };\n}\n",
        &[(Scope::Prod, false)],
    ),
    (
        "a cfg of a function whose parameters take several lines is read",
        "crates/x/src/a.rs",
        "#[cfg(feature = \"transport-multicast\")]\nmod m {\n    #[cfg(feature = \"router-multicast-faces\")]\n    fn run(\n        a: u8,\n        b: u8,\n    ) {\n        fwd.attach_mcast_group(tx);\n    }\n}\n",
        &[(Scope::Prod, false)],
    ),
    (
        "a cfg of a statement of several lines ends with it",
        "crates/x/src/a.rs",
        "#[cfg(feature = \"transport-multicast\")]\nfn run() {\n    #[cfg(feature = \"router-multicast-faces\")]\n    let a = other(\n        1,\n    );\n    fwd.attach_mcast_group(tx);\n}\n",
        &[(Scope::Prod, true)],
    ),
    (
        "a cfg of a statement of several lines does not reach the next block",
        "crates/x/src/a.rs",
        "#[cfg(feature = \"transport-multicast\")]\nfn run() {\n    #[cfg(feature = \"router-multicast-faces\")]\n    let a: u8 =\n        1;\n    if a {\n        fwd.attach_mcast_group(tx);\n    }\n}\n",
        &[(Scope::Prod, true)],
    ),
];

fn features_fixture() -> Vec<(String, Vec<String>)> {
    [
        (
            "router-node",
            &["peer", "wz-runtime-tokio/router-multicast-faces"][..],
        ),
        ("bundle", &["router-node"][..]),
        (
            "optional-form",
            &["wz-runtime-tokio?/router-multicast-faces"][..],
        ),
        (
            "multicast-transport",
            &["peer", "wz-runtime-tokio/transport-multicast"][..],
        ),
        ("peer", &[][..]),
    ]
    .iter()
    .map(|(name, members)| {
        (
            name.to_string(),
            members.iter().map(|m| m.to_string()).collect(),
        )
    })
    .collect()
}

fn selftest_failures() -> Vec<String> {
    let mut failures = Vec::new();
    for (label, rel, src, want) in CLASSIFY {
        let got = classify(rel, src);
        if got != *want {
            failures.push(format!(
                "{label}: expected {}, got {}",
                show_classified(want),
                show_classified(&got)
            ));
        }
    }

    let names = atom_features(&features_fixture());
    let want: BTreeSet<String> = [ATOM_FEATURE, "router-node", "bundle", "optional-form"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    if names != want {
        let sorted: Vec<&String> = names.iter().collect();
        failures.push(format!(
            "the closure of the features that turn the atom on: got {}",
            crate::text::py_str_list(&sorted)
        ));
    }
    let routed: Vec<Vec<String>> = call_sites(
        "crates/y/src/a.rs",
        "#[cfg(feature = \"router-node\")]\nmod node {\n    fn run() {\n        forwarder.attach_mcast_group(tx);\n    }\n}\n",
    )
    .into_iter()
    .map(|(_, _, c)| c)
    .collect();
    if !routed.first().is_some_and(|c| gated_by(c, &names)) {
        let shown: Vec<String> = routed.iter().map(|c| show_cfgs(c)).collect();
        failures.push(format!(
            "a production call under a feature that forwards the atom: [{}]",
            shown.join(", ")
        ));
    }
    let unrelated: Vec<Vec<String>> = call_sites(
        "crates/y/src/a.rs",
        "#[cfg(feature = \"multicast-transport\")]\nfn run() {\n    forwarder.attach_mcast_group(tx);\n}\n",
    )
    .into_iter()
    .map(|(_, _, c)| c)
    .collect();
    if !unrelated.first().is_some_and(|c| !gated_by(c, &names)) {
        let shown: Vec<String> = unrelated.iter().map(|c| show_cfgs(c)).collect();
        failures.push(format!(
            "a feature that does not forward the atom is not its gate: [{}]",
            shown.join(", ")
        ));
    }

    let tree = Corpus::in_memory([
        (
            "crates/y/src/lib.rs",
            "#[cfg(feature = \"outer\")]\nmod drive;\n",
        ),
        (
            "crates/y/src/drive.rs",
            "#[cfg(feature = \"router-node\")]\nmod node;\nmod plain;\n",
        ),
        ("crates/y/src/drive/node.rs", "fn run() {}\n"),
        ("crates/y/src/drive/plain.rs", "fn run() {}\n"),
    ]);
    let got_node = declared_cfgs(&tree, "crates/y/src/drive/node.rs");
    let got_plain = declared_cfgs(&tree, "crates/y/src/drive/plain.rs");
    if got_node != ["feature = \"router-node\"", "feature = \"outer\""] {
        failures.push(format!(
            "a module declared under a cfg, in a module under a cfg: {}",
            show_cfgs(&got_node)
        ));
    }
    if got_plain != ["feature = \"outer\""] {
        failures.push(format!(
            "a module declared bare still inherits its parent's: {}",
            show_cfgs(&got_plain)
        ));
    }

    for (label, src) in [
        (
            "a doc reference is neither call nor def",
            "/// see attach_mcast_group(tx)\n",
        ),
        (
            "a line comment is neither call nor def",
            "// fwd.attach_mcast_group(tx);\n",
        ),
        (
            "a string is neither call nor def",
            "let s = \"fwd.attach_mcast_group(tx);\";\n",
        ),
        (
            "a string over lines is neither call nor def",
            "const S: &str = \"pub fn attach_mcast_group(&self) {\n    fwd.attach_mcast_group(tx);\n}\";\n",
        ),
    ] {
        let got = call_sites("crates/x/src/a.rs", src);
        if !got.is_empty() {
            failures.push(format!("{label}: counted {}", show_sites(&got)));
        }
    }

    let got = call_sites(
        "crates/x/src/a.rs",
        "pub fn attach_mcast_group(&self, tx: T) {}\n",
    );
    if got.iter().map(|(_, s, _)| *s).collect::<Vec<_>>() != [Scope::Def] {
        failures.push(format!(
            "the definition is a def, never a call: counted {}",
            show_sites(&got)
        ));
    }
    let got = call_sites(
        "crates/x/src/a.rs",
        "#[cfg(feature = \"router-multicast-faces\")]\npub fn attach_mcast_group(&self, tx: T) {}\n",
    );
    if !(got.len() == 1 && got[0].1 == Scope::Def && got[0].2.join(" ").contains(ATOM_FEATURE)) {
        failures.push(format!(
            "the definition's own cfg must be read: counted {}",
            show_sites(&got)
        ));
    }
    failures
}

fn selftest() -> Report {
    let failures = selftest_failures();
    let mut report = Report::default();
    for line in &failures {
        report.out(format!("{TAG} SELFTEST FAIL -- {line}"));
    }
    if !failures.is_empty() {
        report.code = 1;
        return report;
    }
    report.out(format!(
        "{TAG} selftest ok -- scope, statement-level cfg and sibling isolation all discriminate; \
         comments, literals and the definition are not calls"
    ));
    report
}

/// The gate.
pub struct McastEgressCallersGate;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &McastEgressCallersGate;

impl Gate for McastEgressCallersGate {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify mcast_egress_callers_gate")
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

    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    fn check(&self, cx: &Context) -> Report {
        match cx.corpus() {
            Ok(corpus) => run(corpus, false),
            Err(e) => {
                let mut report = Report::default();
                report.out(format!("{TAG} INPUT -- {e}"));
                report.code = 2;
                report
            }
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    /// The script's argv: `--selftest` and `--verbose` in any order, nothing else.
    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let unknown: Vec<&str> = argv
            .iter()
            .map(String::as_str)
            .filter(|a| !["--selftest", "--verbose"].contains(a))
            .collect();
        if !unknown.is_empty() {
            let mut report = Report::default();
            report.out(format!("{TAG} unknown argument(s): {}", unknown.join(" ")));
            report.code = 2;
            return report;
        }
        if argv.iter().any(|a| a == "--selftest") {
            return self.selftest(cx);
        }
        let verbose = argv.iter().any(|a| a == "--verbose");
        match cx.corpus() {
            Ok(corpus) => run(corpus, verbose),
            Err(_) => self.check(cx),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "mcast_egress_callers_gate");
    }

    #[test]
    fn mcast_egress_callers_gate_selftest_has_no_failure() {
        assert_eq!(selftest_failures(), Vec::<String>::new());
    }

    #[test]
    fn mcast_egress_callers_gate_classifies_every_fixture() {
        for (label, rel, src, want) in CLASSIFY {
            assert_eq!(classify(rel, src), *want, "{label}");
        }
    }

    #[test]
    fn mcast_egress_callers_gate_reads_module_declarations_up_to_the_crate_root() {
        let tree = Corpus::in_memory([
            (
                "crates/y/src/lib.rs",
                "#[cfg(feature = \"outer\")]\nmod drive;\n",
            ),
            ("crates/y/src/drive/mod.rs", "pub(crate) mod node;\n"),
            ("crates/y/src/drive/node.rs", "fn run() {}\n"),
        ]);
        assert_eq!(
            declared_cfgs(&tree, "crates/y/src/drive/node.rs"),
            vec!["feature = \"outer\"".to_string()]
        );
    }

    #[test]
    fn mcast_egress_callers_gate_finds_the_crate_of_a_file() {
        let packages: Packages = vec![
            ("crates/y".to_string(), features_fixture()),
            ("crates/z".to_string(), Vec::new()),
        ];
        assert!(crate_atom_features("crates/y/src/drive/a.rs", &packages).contains("bundle"));
        assert_eq!(
            crate_atom_features("crates/q/src/a.rs", &packages),
            BTreeSet::from([ATOM_FEATURE.to_string()])
        );
    }

    #[test]
    fn mcast_egress_callers_gate_ignores_braces_in_literals_and_comments() {
        assert_eq!(depth_delta(r#"let s = "{"; let c = '{'; // {"#), 0);
        assert_eq!(depth_delta("fn f() {"), 1);
    }

    #[test]
    fn mcast_egress_callers_gate_reads_calls_in_the_code_alone() {
        let src = "const S: &str = \"{\n    fwd.attach_mcast_group(tx);\n\";\nfn run() {\n    #[cfg(feature = \"router-multicast-faces\")]\n    self.attach_mcast_group(tx);\n}\n";
        let got = call_sites("crates/x/src/a.rs", src);
        assert_eq!(got.len(), 1, "{}", show_sites(&got));
        assert_eq!((got[0].0, got[0].1), (6, Scope::Prod));
        assert!(gated_by(
            &got[0].2,
            &BTreeSet::from([ATOM_FEATURE.to_string()])
        ));
    }

    #[test]
    fn mcast_egress_callers_gate_selftest_prints_ok() {
        let report = selftest();
        assert_eq!(report.code, 0);
        assert!(report
            .stdout
            .starts_with("  mcast-egress-callers: selftest ok"));
    }
}
