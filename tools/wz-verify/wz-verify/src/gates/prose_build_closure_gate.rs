// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `prose-build-closure`: what a crate's own file says its build pulls, held to the closure
//! `cargo metadata` resolves.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! prose_build_closure_gate`. It is the port of the script of the same name, whose output it gave
//! byte for byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! What a crate's own file says its build pulls is held to the closure `cargo metadata` resolves. A
//! sentence in a crate's sources or manifest that says the crate pulls, or no longer pulls, a crate
//! or a native library is adjudicated against the resolved dependency closure of that crate with
//! every feature on; a claim the closure contradicts is a finding.
//!
//! # Differences from the script
//!
//! 1. The files are the corpus's (tracked, and untracked but not ignored; README, case 12),
//!    where the script reads `git ls-files` split on whitespace: a path with a space, or one git
//!    quotes for a non-ASCII byte, names no file there and is read here.
//! 2. A refused `cargo metadata` run prints the script's `RuntimeError` text on stderr, exit 1,
//!    where the script dies with a traceback (exit 1).
//! 3. A failed selftest prints Rust's rendering of the counts and lists it read.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use serde_json::Value;
use wz_corpus::py;
use wz_corpus::pyre::{self, Re};

use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::pylib::cargo_workspaces;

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

fn re(pattern: &str, flags: pyre::Flags) -> Re {
    Re::new(pattern, flags)
}

/// A leading comment marker, so a run of comment lines folds into the one paragraph the sentence
/// was written as.
static MARKER: LazyLock<Re> =
    LazyLock::new(|| re(r"^[ \t]*(?://!|///|//|#|\*/|\*|--)[ \t]?", pyre::NONE));
/// The subject, as the tree writes it; the crate is the one whose directory the file is in. A
/// possessive ("the crate's tree") is no subject: the verb after it belongs to the noun it
/// qualifies.
static SELF: LazyLock<Re> = LazyLock::new(|| {
    re(
        r"\b(?:this|the)\s+(?:crate|package)\b(?!['\x{2019}]s\b)",
        pyre::I,
    )
});
/// A verb that says what a build brings in; `depends on` is another gate's.
static PULL: LazyLock<Re> =
    LazyLock::new(|| re(r"\b(?:pulls?|needs?|requires?|brings?\s+in)\b", pyre::I));
static OWNS: LazyLock<Re> = LazyLock::new(|| {
    re(
        r"\b(?:has|have|carries|carry|ships?|declares?|contains?)\b",
        pyre::I,
    )
});
static BUILD_SCRIPT: LazyLock<Re> = LazyLock::new(|| re(r"\bbuild[\s-]script\b", pyre::I));
/// A full stop or a relative pronoun ends the clause the subject belonged to.
static BREAKS: LazyLock<Re> = LazyLock::new(|| re(r"[.;:—]|\b(?:which|that|whose|who)\b", pyre::I));
static NEGATION: LazyLock<Re> =
    LazyLock::new(|| re(r"\b(?:no|not|never|cannot|without)\b", pyre::I));
/// A token shaped like a crate or tool name: it decides only that an unresolvable object is a
/// claim the gate can see.
static CRATEISH: LazyLock<Re> =
    LazyLock::new(|| re(r"\b[a-z][a-z0-9]*(?:-[a-z0-9]+)+\b", pyre::NONE));
static TOKEN: LazyLock<Re> = LazyLock::new(|| re(r"[A-Za-z0-9][A-Za-z0-9_.-]*", pyre::NONE));
/// A span in quotation marks is reported speech, not a claim the file makes.
static QUOTED: LazyLock<Re> = LazyLock::new(|| re("\"[^\"\\n]*\"|“[^”\\n]*”", pyre::NONE));
static NOT_ALNUM: LazyLock<Re> = LazyLock::new(|| re(r"[^a-z0-9]", pyre::NONE));
static TRAILING_DIGITS: LazyLock<Re> = LazyLock::new(|| re(r"\d+$", pyre::NONE));
static TRAILING_SYS: LazyLock<Re> = LazyLock::new(|| re(r"sys$", pyre::NONE));

const SUBJECT_SPAN: usize = 140;
const OBJECT_SPAN: usize = 70;
const PREVERB_NEGATION_SPAN: usize = 25;
const POSTVERB_NEGATION_SPAN: usize = 30;

/// A site this gate cannot adjudicate: the arm, the file and `<package>:<object>`.
pub type SiteKey = (String, String, String);

/// `UNRESOLVED_DECLARED`: each site the gate cannot adjudicate, and why. Both directions fail:
/// an undeclared unresolvable site, and a declared one that no longer occurs.
pub const UNRESOLVED_DECLARED: [(&str, &str, &str, &str); 5] = [
    (
        "pull",
        "crates/wz-ap-demo-app/Cargo.toml",
        "wz-ap-demo-app:sce-codegen",
        "`sce-codegen` is the codegen BINARY, not a package any cargo graph carries, so the \
         resolve graph has no answer for it; the half of the same sentence a graph CAN answer -- \
         that the crate has no build script -- is adjudicated by this gate's other arm",
    ),
    (
        "pull",
        "crates/wz-runtime-coop/Cargo.toml",
        "wz-runtime-coop:sce-codegen",
        "the same claim about the codegen BINARY, which no cargo graph carries",
    ),
    (
        "pull",
        "crates/wz-runtime-tokio/Cargo.toml",
        "wz-runtime-tokio:sce-codegen",
        "the same claim about the codegen BINARY, which no cargo graph carries",
    ),
    (
        "pull",
        "crates/wz-session-core/Cargo.toml",
        "wz-session-core:sce-codegen",
        "the same claim about the codegen BINARY, which no cargo graph carries",
    ),
    (
        "pull",
        "crates/wz-switchboard-example/Cargo.toml",
        "wz-switchboard-example:sce-codegen",
        "the same claim about the codegen BINARY, which no cargo graph carries",
    ),
];

fn declared_keys() -> BTreeSet<SiteKey> {
    UNRESOLVED_DECLARED
        .iter()
        .map(|(arm, rel, pair, _)| (arm.to_string(), rel.to_string(), pair.to_string()))
        .collect()
}

/// `normalise`: the one bridge between a prose spelling and an index spelling, applied to both.
pub fn normalise(name: &str) -> String {
    let flat = NOT_ALNUM.sub_str(&name.to_lowercase(), "");
    let flat = TRAILING_DIGITS.sub_str(&flat, "");
    TRAILING_SYS.sub_str(&flat, "")
}

/// The text from the start that holds at most `n` characters: `text[:n]`.
fn head(text: &str, n: usize) -> &str {
    match text.char_indices().nth(n) {
        Some((at, _)) => &text[..at],
        None => text,
    }
}

/// The last `n` characters of the text: `text[-n:]`.
fn last(text: &str, n: usize) -> &str {
    let count = text.chars().count();
    if count <= n {
        return text;
    }
    match text.char_indices().nth(count - n) {
        Some((at, _)) => &text[at..],
        None => "",
    }
}

/// A package name and the names its dependencies name.
pub type Edges = BTreeSet<(String, String)>;

/// `build_edges`: the direct normal and build edges each manifest declares.
pub fn build_edges(packages: &[Value]) -> Edges {
    let mut out = Edges::new();
    for pkg in packages {
        let name = str_of(pkg, "name");
        for dep in pkg
            .get("dependencies")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let kind = dep.get("kind");
            let normal_or_build = match kind {
                None | Some(Value::Null) => true,
                Some(Value::String(k)) => k == "build",
                _ => false,
            };
            if normal_or_build {
                out.insert((name.to_string(), str_of(dep, "name").to_string()));
            }
        }
    }
    out
}

fn str_of<'v>(value: &'v Value, key: &str) -> &'v str {
    value.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// `reachable`: every package `start` brings into a build, at any depth.
pub fn reachable(edges: &Edges, start: &str) -> BTreeSet<String> {
    let mut out: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for (src, dst) in edges {
        out.entry(src.as_str()).or_default().insert(dst.as_str());
    }
    let mut seen = BTreeSet::new();
    let mut stack = vec![start.to_string()];
    while let Some(at) = stack.pop() {
        for next in out.get(at.as_str()).into_iter().flatten() {
            if seen.insert(next.to_string()) {
                stack.push(next.to_string());
            }
        }
    }
    seen
}

fn custom_build(pkg: &Value) -> bool {
    pkg.get("targets")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .any(|t| {
            t.get("kind")
                .and_then(Value::as_array)
                .is_some_and(|k| k.len() == 1 && k[0].as_str() == Some("custom-build"))
        })
}

/// Normalised name -> the packages that spell it.
pub type Vocabulary = BTreeMap<String, BTreeSet<String>>;

/// `build_time_vocabulary`: every package with a build script, by its name, and every `links`
/// value, by the package that declares it.
pub fn build_time_vocabulary(packages: &[Value]) -> Vocabulary {
    let mut vocab = Vocabulary::new();
    for pkg in packages {
        let name = str_of(pkg, "name");
        if custom_build(pkg) {
            vocab
                .entry(normalise(name))
                .or_default()
                .insert(name.to_string());
        }
        if let Some(links) = pkg
            .get("links")
            .and_then(Value::as_str)
            .filter(|l| !l.is_empty())
        {
            vocab
                .entry(normalise(links))
                .or_default()
                .insert(name.to_string());
        }
    }
    vocab
}

/// `has_build_script`.
pub fn has_build_script(packages: &[Value]) -> BTreeSet<String> {
    packages
        .iter()
        .filter(|p| custom_build(p))
        .map(|p| str_of(p, "name").to_string())
        .collect()
}

/// `owners`: (directory, package) of every workspace member, the longest path first.
pub fn owners(packages: &[Value], members: &[String]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = packages
        .iter()
        .filter(|p| members.iter().any(|m| m == str_of(p, "id")))
        .map(|p| {
            let manifest = str_of(p, "manifest_path");
            let parent = py::dirname(manifest);
            (parent, str_of(p, "name").to_string())
        })
        .collect();
    out.sort_by_key(|(dir, _)| std::cmp::Reverse(dir.chars().count()));
    out
}

/// `paragraphs`: runs of non-blank lines, comment markers stripped, joined with spaces, each with
/// the line it starts on.
pub fn paragraphs(text: &str) -> Vec<(String, usize)> {
    let mut out = Vec::new();
    let mut buf: Vec<String> = Vec::new();
    let mut start = 0;
    for (i, line) in text.split('\n').enumerate() {
        let body = MARKER.sub_str(line, "");
        let body = py::strip(&body);
        if body.is_empty() {
            if !buf.is_empty() {
                out.push((buf.join(" "), start));
                buf.clear();
            }
            continue;
        }
        if buf.is_empty() {
            start = i + 1;
        }
        buf.push(body.to_string());
    }
    if !buf.is_empty() {
        out.push((buf.join(" "), start));
    }
    out
}

/// What `resolve_object` finds: the token that bit, the package it names, or why it names none.
type Resolved = (Option<String>, Option<String>, Option<String>);

/// `resolve_object`: the first object token whose normalisation is a key; a key several packages
/// share resolves to none of them.
pub fn resolve_object(tail: &str, vocab: &Vocabulary) -> Resolved {
    for m in TOKEN.finditer(tail) {
        let token = m.whole();
        let key = normalise(token);
        let Some(candidates) = vocab.get(&key).filter(|_| !key.is_empty()) else {
            continue;
        };
        if candidates.len() > 1 {
            let names: Vec<&str> = candidates.iter().map(String::as_str).collect();
            return (
                Some(token.to_string()),
                None,
                Some(format!(
                    "`{token}` normalises onto {} build-time packages ({}), and adjudicating \
                     against a guess is how a gate reports on the wrong subject",
                    candidates.len(),
                    names.join(", ")
                )),
            );
        }
        return (Some(token.to_string()), candidates.first().cloned(), None);
    }
    (None, None, None)
}

/// The adjudicated claims of each arm.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub build_script: usize,
    pub pull_denied: usize,
    pub pull_stated: usize,
}

/// What a scan gives: the counts, the findings and the unresolvable sites.
#[derive(Debug, Default)]
pub struct Scanned {
    pub counts: Counts,
    pub findings: Vec<String>,
    pub unresolved: BTreeSet<SiteKey>,
}

/// One file the scan may read: its path, and its text when it is UTF-8.
pub type ScanFile = (String, Option<String>);

/// `scan`: every file a workspace member owns, read for the two arms' claims.
pub fn scan(
    files: &[ScanFile],
    owner_of: &dyn Fn(&str) -> Option<String>,
    edges: &Edges,
    scripted: &BTreeSet<String>,
    vocab: &Vocabulary,
) -> Scanned {
    let mut out = Scanned::default();
    let declared = declared_keys();
    let mut order: Vec<&ScanFile> = files.iter().collect();
    order.sort_by(|a, b| a.0.cmp(&b.0));
    for (rel, text) in order {
        // The frozen ledger is prose about this tree, not a claim by a crate.
        if rel.starts_with("docs/.atomic/") {
            continue;
        }
        let Some(package) = owner_of(rel) else {
            continue;
        };
        let Some(text) = text else {
            continue;
        };
        for (raw, line) in paragraphs(text) {
            // Offsets are kept, so a finding still names the right line.
            let para = QUOTED.sub(&raw, |m| " ".repeat(m.whole().chars().count()));
            for subject in SELF.finditer(&para) {
                let rest = head(&para[subject.end()..], SUBJECT_SPAN);
                if let Some(owns) = OWNS.search(rest) {
                    if !BREAKS.is_match(&rest[..owns.start()]) {
                        let after = head(&rest[owns.end()..], OBJECT_SPAN);
                        if let Some(script) = BUILD_SCRIPT.search(after) {
                            if !BREAKS.is_match(&after[..script.start()]) {
                                out.counts.build_script += 1;
                                let denied = NEGATION.is_match(&after[..script.start()]);
                                let actual = scripted.contains(&package);
                                if denied && actual {
                                    out.findings.push(format!(
                                        "{rel}:{line}: prose says `{package}` has no build \
                                         script and its manifest declares a `custom-build` \
                                         target. The claim is about the crate this file \
                                         belongs to, and cargo answers it exactly."
                                    ));
                                } else if !denied && !actual {
                                    out.findings.push(format!(
                                        "{rel}:{line}: prose says `{package}` has a build \
                                         script and its manifest declares no `custom-build` \
                                         target."
                                    ));
                                }
                            }
                        }
                    }
                }

                let Some(pull) = PULL.search(rest) else {
                    continue;
                };
                if BREAKS.is_match(&rest[..pull.start()]) {
                    continue;
                }
                let tail = head(&rest[pull.end()..], OBJECT_SPAN);
                let (token, obj, why) = resolve_object(tail, vocab);
                let denied = NEGATION.is_match(head(tail, POSTVERB_NEGATION_SPAN))
                    || NEGATION.is_match(last(&rest[..pull.start()], PREVERB_NEGATION_SPAN));
                let Some(obj) = obj else {
                    // Only a claim the gate can see is one it must answer for: a denial naming
                    // something shaped like a crate.
                    let crateish = CRATEISH.search(tail);
                    let Some(crateish) = crateish.filter(|_| denied) else {
                        continue;
                    };
                    let named = token.unwrap_or_else(|| crateish.whole().to_string());
                    let key: SiteKey = (
                        "pull".to_string(),
                        rel.clone(),
                        format!("{package}:{named}"),
                    );
                    if !declared.contains(&key) {
                        let why = why.unwrap_or_else(|| {
                            "no package in the resolve graph spells that name, so there is \
                             nothing to reach"
                                .to_string()
                        });
                        out.findings.push(format!(
                            "{rel}:{line}: `{package}` denies pulling `{named}` and this gate \
                             cannot adjudicate it -- {why}. Unclassified is not a pass: rewrite \
                             the sentence to name a package the graph carries, or declare the \
                             site in `UNRESOLVED_DECLARED` with the reason."
                        ));
                    }
                    out.unresolved.insert(key);
                    continue;
                };
                let token = token.unwrap_or_default();
                let reached = reachable(edges, &package).contains(&obj);
                if denied {
                    out.counts.pull_denied += 1;
                    if reached {
                        out.findings.push(format!(
                            "{rel}:{line}: prose says `{package}` pulls no `{obj}` (written \
                             `{token}`), and `cargo metadata --all-features` reaches it over \
                             normal and build edges. Item 530's first measured case is a DENIAL \
                             a build-script chain carries, and this is the crate that chain runs \
                             through."
                        ));
                    }
                } else {
                    out.counts.pull_stated += 1;
                    if !reached {
                        out.findings.push(format!(
                            "{rel}:{line}: prose says `{package}` pulls `{obj}` (written \
                             `{token}`), and `cargo metadata --all-features` does not reach it \
                             over normal or build edges at all."
                        ));
                    }
                }
            }
        }
    }
    out
}

/// `owner_resolver`: the package whose directory holds the file, the longest directory first.
pub fn owner_resolver(
    table: Vec<(String, String)>,
    root: String,
) -> impl Fn(&str) -> Option<String> {
    move |rel: &str| {
        let full = format!("{root}/{rel}");
        table
            .iter()
            .find(|(directory, _)| full.starts_with(&format!("{directory}/")))
            .map(|(_, package)| package.clone())
    }
}

const FLOOR: &str = "A population of zero reports green whatever the tree says, so this arm \
                     cannot be allowed to go quiet on its own. Both arms had a subject when this \
                     was written. Two things bring it to zero and they need opposite answers: \
                     the derivation stopped matching a form the tree still writes (fix the \
                     derivation), or the tree genuinely stopped writing that claim (retire the \
                     arm deliberately, in a commit that says so). Neither is a green run.";

fn run_check(cx: &Context) -> Report {
    let corpus = match cx.corpus() {
        Ok(corpus) => corpus,
        Err(e) => return Report::refused(e.to_string()),
    };
    let merged = match cargo_workspaces::merged_active(corpus) {
        Ok(merged) => merged,
        Err(e) => return Report::refused(format!("RuntimeError: {e}")),
    };
    let root = match corpus.root() {
        Some(root) => root.display().to_string(),
        None => return Report::refused("prose-build-closure: the corpus has no root on disk"),
    };
    let edges = build_edges(&merged.packages);
    let scripted = has_build_script(&merged.packages);
    let vocab = build_time_vocabulary(&merged.packages);
    let table = owners(&merged.packages, &merged.workspace_members);
    let files: Vec<ScanFile> = corpus
        .files()
        .iter()
        .map(|f| {
            let text = f
                .bytes()
                .ok()
                .and_then(|b| std::str::from_utf8(b).ok())
                .map(py::universal_newlines);
            (f.path().to_string(), text)
        })
        .collect();
    let owner_of = owner_resolver(table, root);
    let scanned = scan(&files, &owner_of, &edges, &scripted, &vocab);
    report_of(scanned)
}

/// The verdict on a scan, as `check()` prints it.
fn report_of(scanned: Scanned) -> Report {
    let mut report = Report::default();
    let Scanned {
        counts,
        mut findings,
        unresolved,
    } = scanned;
    for (n, label) in [
        (counts.build_script, "build-script claim"),
        (counts.pull_denied, "denied build-closure claim"),
    ] {
        if n == 0 {
            report.out(format!(
                "prose-build-closure: FAIL -- no {label} was adjudicated. {FLOOR}"
            ));
            report.code = 1;
            return report;
        }
    }
    for (arm, rel, pair) in declared_keys().difference(&unresolved) {
        findings.push(format!(
            "{rel}: `UNRESOLVED_DECLARED` holds the {arm} site `{pair}`, and the scan no longer \
             finds it. A declaration that outlives its site is a permission slip nobody re-reads \
             -- delete the row."
        ));
    }
    if !findings.is_empty() {
        report.out(format!(
            "prose-build-closure: FAIL -- {} finding(s)",
            findings.len()
        ));
        for line in &findings {
            report.out(format!("  {line}"));
        }
        report.code = 1;
        return report;
    }
    report.out(format!(
        "prose-build-closure: {} build-script claim(s), {} denied and {} stated build-closure \
         claim(s) all agree with `cargo metadata --all-features`, {} site(s) declared \
         unresolvable and all still present",
        counts.build_script,
        counts.pull_denied,
        counts.pull_stated,
        UNRESOLVED_DECLARED.len()
    ));
    report
}

/// `_fixture`: the graph is `alpha` -> `beta` -> `libtool`, with no direct edge from `alpha` to
/// `libtool`; `alpha` carries a build script and `beta` none. The prose spells the tool
/// `libtool2` and the index `libtool`.
fn fixture() -> Vec<(&'static str, &'static str)> {
    vec![
        (
            concat!("alpha/ok_script.", "rs"),
            "// this crate has a build script today.\n",
        ),
        (
            concat!("beta/ok_noscript.", "rs"),
            "// this crate has no build script today.\n",
        ),
        (
            concat!("beta/ok_denial.", "rs"),
            "// this crate pulls no libgone2 at all.\n",
        ),
        (
            concat!("beta/ok_stated.", "rs"),
            "// this crate pulls libtool2 for codegen.\n",
        ),
        (
            concat!("alpha/ok_break.", "rs"),
            "// this crate is small. Nothing pulls libtool2.\n",
        ),
        (
            concat!("alpha/ok_possessive.", "rs"),
            "// the crate's version when the build has no git, as the build script asks it.\n",
        ),
        (
            concat!("alpha/ok_quoted.", "rs"),
            "// It used to end \"this crate pulls no libtool2\", and that was FALSE.\n",
        ),
        (
            concat!("alpha/bad_script.", "rs"),
            "// this crate has no build script today.\n",
        ),
        (
            concat!("beta/bad_script.", "rs"),
            "// this crate has a build script today.\n",
        ),
        (
            concat!("alpha/bad_chain.", "rs"),
            "// this crate pulls no libtool2 at all.\n",
        ),
        (
            concat!("beta/bad_longer.", "rs"),
            "// this crate no longer pulls libtool2 here.\n",
        ),
        (
            concat!("beta/bad_stated.", "rs"),
            "// this crate pulls libgone2 for codegen.\n",
        ),
        (
            concat!("beta/bad_unknown.", "rs"),
            "// this crate pulls no sce-codegen here.\n",
        ),
        (
            concat!("outside/quiet.", "rs"),
            "// this crate pulls no libtool2 at all.\n",
        ),
    ]
}

/// The scan of the fixture, as the script's selftest runs it.
fn scan_fixture() -> Scanned {
    let edges: Edges = [("alpha", "beta"), ("beta", "libtool")]
        .into_iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect();
    let scripted: BTreeSet<String> = ["alpha", "libtool"]
        .into_iter()
        .map(str::to_string)
        .collect();
    let mut vocab = Vocabulary::new();
    for name in ["libtool", "libgone"] {
        vocab
            .entry(normalise(name))
            .or_default()
            .insert(name.to_string());
    }
    let home = "/fixture".to_string();
    let mut table = vec![
        (format!("{home}/alpha"), "alpha".to_string()),
        (format!("{home}/beta"), "beta".to_string()),
    ];
    table.sort_by_key(|(dir, _)| std::cmp::Reverse(dir.chars().count()));
    let files: Vec<ScanFile> = fixture()
        .into_iter()
        .map(|(rel, body)| (rel.to_string(), Some(body.to_string())))
        .collect();
    let owner_of = owner_resolver(table, home);
    scan(&files, &owner_of, &edges, &scripted, &vocab)
}

/// The script's selftest over the scan of the fixture: the line it prints, and whether it held.
fn judge_fixture(scanned: &Scanned) -> (String, bool) {
    let expected_findings: BTreeSet<&str> = [
        concat!("alpha/bad_script.", "rs"),
        concat!("beta/bad_script.", "rs"),
        concat!("alpha/bad_chain.", "rs"),
        concat!("beta/bad_longer.", "rs"),
        concat!("beta/bad_stated.", "rs"),
        concat!("beta/bad_unknown.", "rs"),
    ]
    .into_iter()
    .collect();
    let expected_unresolved: BTreeSet<SiteKey> = [(
        "pull".to_string(),
        concat!("beta/bad_unknown.", "rs").to_string(),
        "beta:sce-codegen".to_string(),
    )]
    .into_iter()
    .collect();
    let want = Counts {
        build_script: 4,
        pull_denied: 3,
        pull_stated: 2,
    };
    if scanned.counts != want {
        return (
            format!(
                "prose-build-closure: SELFTEST FAIL -- the fixture offers four build-script \
                 claims, three denials and two stated pulls, and the scan counted {:?}. A \
                 sentence owned by no workspace member, one broken by a full stop, one QUOTED so a \
                 round can retract it, and one whose subject is a possessive must none of them be \
                 counted.",
                scanned.counts
            ),
            false,
        );
    }
    if scanned
        .findings
        .iter()
        .any(|f| f.starts_with(concat!("alpha/ok_quoted.", "rs")))
    {
        return (
            "prose-build-closure: SELFTEST FAIL -- a false claim QUOTED in order to be \
             retracted must not be a finding. R2161 is the counterexample: a round that renames \
             a thing has to be able to write down what it used to be called, and a gate that \
             reds its own correction is the phrase list item 530 rejects."
                .to_string(),
            false,
        );
    }
    let chain: Vec<&String> = scanned
        .findings
        .iter()
        .filter(|f| f.starts_with(concat!("alpha/bad_chain.", "rs")))
        .collect();
    if chain.len() != 1 || !chain[0].contains("build-script chain carries") {
        return (
            format!(
                "prose-build-closure: SELFTEST FAIL -- a denial of a package the build closure \
                 reaches through a CHAIN must be a finding; a direct-edge check would swallow \
                 it, which is the sentence item 530 was opened for. Got {chain:?}"
            ),
            false,
        );
    }
    if scanned.unresolved != expected_unresolved {
        return (
            format!(
                "prose-build-closure: SELFTEST FAIL -- a denial naming something no package \
                 spells must land unresolvable; the scan said {:?}",
                scanned.unresolved
            ),
            false,
        );
    }
    let hit: BTreeSet<&str> = scanned
        .findings
        .iter()
        .map(|f| f.split(':').next().unwrap_or_default())
        .collect();
    if hit != expected_findings {
        return (
            format!(
                "prose-build-closure: SELFTEST FAIL -- expected findings on {expected_findings:?} \
                 and got {hit:?}"
            ),
            false,
        );
    }
    (
        "prose-build-closure: selftest OK -- catches a build script a crate denies and one it \
         claims without having, a denial of a package the closure reaches through a CHAIN, a \
         `no longer` denial, a stated pull of a package nothing reaches and a denial naming no \
         package at all; spares both true polarities, a clause a full stop breaks, a false claim \
         QUOTED so a round can retract it, a possessive that is no subject, and a file no \
         workspace member owns"
            .to_string(),
        true,
    )
}

fn selftest() -> Report {
    let (line, held) = judge_fixture(&scan_fixture());
    let mut report = Report::default();
    report.out(line);
    report.code = if held { 0 } else { 1 };
    report
}

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &ProseBuildClosureGate;

/// The gate.
pub struct ProseBuildClosureGate;

impl Gate for ProseBuildClosureGate {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify prose_build_closure_gate")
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

    fn check(&self, cx: &Context) -> Report {
        run_check(cx)
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match argv {
            [mode] if mode == "--check" => run_check(cx),
            [mode] if mode == "--selftest" => selftest(),
            _ => {
                let mut report = Report::default();
                report.out("usage: wz-verify prose_build_closure_gate --check | --selftest");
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
        assert_eq!(super::GATE.name(), "prose_build_closure_gate");
    }

    #[test]
    fn prose_build_closure_selftest_holds() {
        let scanned = scan_fixture();
        assert_eq!(
            scanned.counts,
            Counts {
                build_script: 4,
                pull_denied: 3,
                pull_stated: 2
            }
        );
        let (line, held) = judge_fixture(&scanned);
        assert!(held, "{line}");
        let report = selftest();
        assert_eq!(report.code, 0);
        assert!(report
            .stdout
            .starts_with("prose-build-closure: selftest OK -- catches a build script"));
    }

    #[test]
    fn prose_build_closure_a_chain_is_reached_and_a_quote_is_spared() {
        let scanned = scan_fixture();
        let chain: Vec<&String> = scanned
            .findings
            .iter()
            .filter(|f| f.starts_with(concat!("alpha/bad_chain.", "rs:1: ")))
            .collect();
        assert_eq!(chain.len(), 1);
        assert!(chain[0].contains("pulls no `libtool` (written `libtool2`)"));
        assert!(!scanned.findings.iter().any(|f| f.starts_with("alpha/ok_")));
        assert!(!scanned.findings.iter().any(|f| f.starts_with("outside/")));
    }

    #[test]
    fn prose_build_closure_normalises_both_spellings_onto_one_key() {
        assert_eq!(normalise("libxml2"), "libxml");
        assert_eq!(normalise("libxml"), "libxml");
        assert_eq!(normalise("lwip-sys"), "lwip");
        assert_eq!(normalise("Lwip"), "lwip");
        assert_eq!(normalise("2"), "");
    }

    #[test]
    fn prose_build_closure_refuses_an_ambiguous_object() {
        let mut vocab = Vocabulary::new();
        for name in ["libz-sys", "libz"] {
            vocab
                .entry(normalise(name))
                .or_default()
                .insert(name.to_string());
        }
        let (token, obj, why) = resolve_object(" no libz2 here", &vocab);
        assert_eq!(token.as_deref(), Some("libz2"));
        assert_eq!(obj, None);
        assert!(why
            .expect("two packages share the key")
            .contains("(libz, libz-sys)"));
    }

    #[test]
    fn prose_build_closure_folds_comment_lines_into_one_paragraph() {
        let got = paragraphs("//! this crate has\n//! no build script\n\n# a second\n");
        assert_eq!(
            got,
            vec![
                ("this crate has no build script".to_string(), 1),
                ("a second".to_string(), 4)
            ]
        );
    }

    #[test]
    fn prose_build_closure_counts_char_spans_as_python_does() {
        assert_eq!(head("— ab", 2), "— ");
        assert_eq!(last("ab—c", 2), "—c");
        assert_eq!(last("ab", 5), "ab");
    }

    #[test]
    fn prose_build_closure_a_stale_declaration_and_a_zero_floor_fail() {
        let report = report_of(Scanned {
            counts: Counts {
                build_script: 1,
                pull_denied: 0,
                pull_stated: 0,
            },
            ..Scanned::default()
        });
        assert_eq!(report.code, 1);
        assert!(report.stdout.starts_with(
            "prose-build-closure: FAIL -- no denied build-closure claim was adjudicated."
        ));
        let report = report_of(Scanned {
            counts: Counts {
                build_script: 1,
                pull_denied: 1,
                pull_stated: 0,
            },
            ..Scanned::default()
        });
        assert_eq!(report.code, 1);
        assert!(report.stdout.starts_with(
            "prose-build-closure: FAIL -- 5 finding(s)\n  crates/wz-ap-demo-app/Cargo.toml: "
        ));
    }

    #[test]
    fn prose_build_closure_reads_the_edges_and_the_owners() {
        let packages: Vec<Value> = serde_json::from_str(
            r#"[
                {"id": "a 1", "name": "a", "manifest_path": "/r/crates/a/Cargo.toml",
                 "targets": [{"kind": ["lib"]}, {"kind": ["custom-build"]}],
                 "dependencies": [{"name": "b", "kind": null}, {"name": "c", "kind": "dev"},
                                  {"name": "d", "kind": "build"}]},
                {"id": "b 1", "name": "b", "manifest_path": "/r/crates/a/b/Cargo.toml",
                 "links": "z", "targets": [], "dependencies": []}
            ]"#,
        )
        .expect("the fixture is JSON");
        let edges = build_edges(&packages);
        assert_eq!(
            edges
                .iter()
                .map(|(a, b)| format!("{a}>{b}"))
                .collect::<Vec<_>>(),
            ["a>b", "a>d"]
        );
        assert_eq!(
            has_build_script(&packages).into_iter().collect::<Vec<_>>(),
            ["a"]
        );
        let vocab = build_time_vocabulary(&packages);
        assert_eq!(vocab.get("z").map(|s| s.len()), Some(1));
        let members = vec!["a 1".to_string(), "b 1".to_string()];
        let table = owners(&packages, &members);
        assert_eq!(table[0].1, "b");
        let owner_of = owner_resolver(table, "/r".to_string());
        assert_eq!(
            owner_of(concat!("crates/a/b/src/lib.", "rs")).as_deref(),
            Some("b")
        );
        assert_eq!(
            owner_of(concat!("crates/a/src/lib.", "rs")).as_deref(),
            Some("a")
        );
        assert_eq!(owner_of(concat!("crates/ab/x.", "rs")), None);
    }
}
