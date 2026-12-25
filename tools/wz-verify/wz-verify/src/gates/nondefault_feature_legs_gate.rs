// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `nondefault-feature-legs`: every non-default feature of the engine and session crates is turned
//! on by a leg of the non-default tests gate, or a row here says where else it is exercised.
//!
//! The pre-push hook and `scripts/run-ci.sh` run this gate as `scripts/wz-verify.sh
//! nondefault_feature_legs_gate`, in place of its script. The script stays for the modules that
//! import it (`capi_library_build`, `pinned_library_gate`), until they are ported.
//!
//! The port of `scripts/lib/nondefault_feature_legs_gate.py`, whose docstring states the defect,
//! how the population is derived and what a row of each kind must hold. The script's `GOVERNED`
//! and `EXEMPT` are read from its syntax ([`tables`]), so a row a lane adds there is a row of this
//! gate, and the legs from the table of legs through `row_table`, as the script reads them. `--check` (or no
//! argument) and `--selftest` print what the script prints, on the same streams, with the same
//! exit codes.
//!
//! Deliberate differences:
//!
//! 1. A file is read from the corpus, not the disk: a file git ignores is no evidence and no
//!    manifest, and a crate's Rust sources are its corpus files. A tree with no such file reads
//!    the same.
//! 2. Where the script dies on an exception it does not catch (a forwarded-to crate's manifest
//!    whose `[features]` table it cannot read), it prints a traceback and exits 1; the port prints
//!    the traceback's last line (`ValueError: <message>`) on stderr and exits 1.
//! 3. A selftest failure names what it saw in Rust's debug form, not Python's `repr`; a passing
//!    selftest prints the same line.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use wz_corpus::argparse::{Arg, Cli, Group};
use wz_corpus::py;
use wz_corpus::pyre::{self, Re};
use wz_corpus::Corpus;

use crate::gate::{prog, Context, Gate, Origin, Reads, Report};
use crate::pylib::row_table;
use crate::text::{py_str, py_str_list, py_tuple};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
/// The whole tree: the evidence of a row of `EXEMPT` is any file its row names.
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &[],
};

pub const LEGS_FILE: &str = row_table::LEGS_TABLE;

const KINDS: [&str; 3] = ["forward", "lane", "gap"];

/// Why no leg turns a feature on: `kind` is `forward`, `lane` or `gap` (the module doc).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exemption {
    pub kind: String,
    pub reason: String,
    pub evidence: Vec<(String, String)>,
}

/// A row of the kind, the reason and the evidence given.
pub fn row(kind: &str, reason: &str, evidence: &[(&str, &str)]) -> Exemption {
    Exemption {
        kind: kind.to_string(),
        reason: reason.to_string(),
        evidence: evidence
            .iter()
            .map(|(path, needle)| (path.to_string(), needle.to_string()))
            .collect(),
    }
}

/// The rows by (crate, feature), as the script's dict is keyed.
pub type Exempt = BTreeMap<(String, String), Exemption>;

/// The script that keeps the gate's two tables, `GOVERNED` and `EXEMPT`, which this port reads
/// from the script's own syntax: one table each, which lanes add rows to where they always did
/// and every reader reads (`retired_script_gate` declares them the script's data).
pub const SCRIPT: &str = "scripts/lib/nondefault_feature_legs_gate.py";
const DATA: [&str; 2] = ["GOVERNED", "EXEMPT"];

/// The script's `GOVERNED` and `EXEMPT`, read from `source`; an error names what does not read.
pub fn tables(source: &str) -> Result<(Vec<String>, Exempt), String> {
    use crate::gates::retired_script_gate::{assigned, string_items};
    use wz_corpus::ast::K;
    let tree =
        wz_corpus::pyparse::parse(source).map_err(|e| format!("{SCRIPT} does not parse ({e})"))?;
    let [governed_name, exempt_name] = DATA;
    let governed = assigned(&tree, governed_name)
        .and_then(|value| string_items(&tree, value))
        .ok_or_else(|| format!("{SCRIPT}: {governed_name} is no module-level tuple of strings"))?;
    let unread = |what: &str| format!("{SCRIPT}: {exempt_name} {what}");
    let value = assigned(&tree, exempt_name).ok_or_else(|| unread("is not assigned"))?;
    let K::Dict { keys, values } = tree.kind(value) else {
        return Err(unread("is no dict literal"));
    };
    let mut rows = Exempt::new();
    for (key, value) in keys.iter().zip(values) {
        let pair = key.and_then(|key| string_items(&tree, key));
        let Some([krate, feature]) = pair.as_deref() else {
            return Err(unread(
                "holds a key that is no (crate, feature) pair of strings",
            ));
        };
        let label = format!("({krate}, {feature})");
        let K::Call {
            func,
            args,
            keywords,
        } = tree.kind(*value)
        else {
            return Err(unread(&format!("holds {label}, which is no Exemption(..)")));
        };
        if tree.name_id(*func) != Some("Exemption")
            || !keywords.is_empty()
            || !(2..=3).contains(&args.len())
        {
            return Err(unread(&format!(
                "holds {label}, which is no Exemption(kind, reason[, evidence])"
            )));
        }
        let (Some(kind), Some(reason)) = (tree.const_str(args[0]), tree.const_str(args[1])) else {
            return Err(unread(&format!(
                "holds {label}, whose kind or reason is no string"
            )));
        };
        let mut evidence = Vec::new();
        if let Some(&items) = args.get(2) {
            let K::Tuple { elts, .. } = tree.kind(items) else {
                return Err(unread(&format!(
                    "holds {label}, whose evidence is no tuple"
                )));
            };
            for &item in elts {
                match string_items(&tree, item).as_deref() {
                    Some([path, needle]) => evidence.push((path.clone(), needle.clone())),
                    _ => {
                        return Err(unread(&format!(
                            "holds {label}, whose evidence holds no (path, text) pair"
                        )))
                    }
                }
            }
        }
        let row = Exemption {
            kind: kind.to_string(),
            reason: reason.to_string(),
            evidence,
        };
        rows.insert((krate.clone(), feature.clone()), row);
    }
    Ok((governed, rows))
}

/// One row of the legs table: the package, the features its field names and whether it says
/// `-default`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Leg {
    pub package: String,
    pub features: Vec<String>,
    pub no_default: bool,
}

/// A `[features]` table: each feature and what it turns on.
pub type Features = BTreeMap<String, Vec<String>>;

// ── reading ─────────────────────────────────────────────────────────────────

/// `line` without a TOML comment; a `#` inside a string is kept.
fn strip_comment(line: &str) -> &str {
    let mut quoted = false;
    for (i, ch) in line.char_indices() {
        if ch == '"' {
            quoted = !quoted;
        } else if ch == '#' && !quoted {
            return &line[..i];
        }
    }
    line
}

static ENTRY: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^\s*([A-Za-z0-9_][A-Za-z0-9_-]*)\s*=\s*\[(.*?)\]",
        pyre::MS,
    )
});
static KEY: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^\s*([A-Za-z0-9_][A-Za-z0-9_-]*)\s*=", pyre::M));
static QUOTED: LazyLock<Re> = LazyLock::new(|| Re::new(r#""([^"]*)""#, pyre::NONE));
static DEP_TABLE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"\[(?:target\..+\.)?(?:dev-|build-)?dependencies\]",
        pyre::NONE,
    )
});

/// The `[features]` table of a manifest; the error is a key the table holds that is not a list.
pub fn manifest_features(text: &str) -> Result<Features, String> {
    let lines = py::splitlines(text);
    let Some(start) = lines
        .iter()
        .position(|line| py::strip(line) == "[features]")
    else {
        return Ok(Features::new());
    };
    let mut body = Vec::new();
    for line in &lines[start + 1..] {
        if py::lstrip(line).starts_with('[') {
            break;
        }
        body.push(strip_comment(line));
    }
    let joined = body.join("\n");
    let mut out = Features::new();
    for m in ENTRY.finditer(&joined) {
        out.insert(m.g(1).to_string(), QUOTED.findall(m.g(2)));
    }
    let keys: BTreeSet<String> = KEY.findall(&joined).into_iter().collect();
    let read: BTreeSet<String> = out.keys().cloned().collect();
    if keys != read {
        let missing: Vec<&String> = keys.difference(&read).collect();
        return Err(format!(
            "[features] keys read as no list: {}",
            py_str_list(&missing)
        ));
    }
    Ok(out)
}

/// What `start` turns on in the crate itself: a `dep:` or `dep/feat` entry is another crate's.
pub fn closure(features: &Features, start: &[String]) -> BTreeSet<String> {
    let mut seen = BTreeSet::new();
    let mut stack: Vec<String> = start.to_vec();
    while let Some(name) = stack.pop() {
        if seen.contains(&name) {
            continue;
        }
        let Some(turns_on) = features.get(&name) else {
            continue;
        };
        stack.extend(
            turns_on
                .iter()
                .filter(|e| !e.starts_with("dep:") && !e.contains('/'))
                .cloned(),
        );
        seen.insert(name);
    }
    seen
}

/// The legs of the table of legs, as `row_table.legs` reads them; the script's `ValueError`
/// where it is none.
pub fn legs(text: &str) -> Result<Vec<Leg>, String> {
    let table = row_table::parse(text)?;
    let mut out = Vec::new();
    for leg in row_table::legs(&table)? {
        // An `@env:NAME=VALUE` token sets the leg's environment and turns no feature on.
        let names: Vec<&str> = leg
            .tokens
            .iter()
            .map(String::as_str)
            .filter(|t| !t.starts_with("@env:"))
            .collect();
        out.push(Leg {
            package: leg.package.clone(),
            features: names
                .iter()
                .filter(|n| **n != "-default")
                .map(|n| n.to_string())
                .collect(),
            no_default: names.contains(&"-default"),
        });
    }
    Ok(out)
}

// ── the tree ────────────────────────────────────────────────────────────────

/// The text of a file of the tree, or none when there is none.
fn read(corpus: &Corpus, path: &str) -> Option<String> {
    match corpus.text(path) {
        Ok(Some(text)) => Some(py::universal_newlines(text)),
        _ => None,
    }
}

/// The Rust sources of a crate, as (path, text): its `src`, `tests`, `benches` and `examples`,
/// each in pathlib's order, then its `build.rs`.
fn rust(corpus: &Corpus, krate: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    for sub in ["src", "tests", "benches", "examples"] {
        let prefix = format!("crates/{krate}/{sub}/");
        let mut paths: Vec<&str> = corpus
            .files_in(&[format!("{prefix}**/*.rs")])
            .map(|file| file.path())
            .filter(|path| path.starts_with(&prefix) && path.ends_with(".rs"))
            .collect();
        paths.sort_by(|a, b| a.split('/').cmp(b.split('/')));
        for path in paths {
            if let Some(text) = read(corpus, path) {
                found.push((path.to_string(), text));
            }
        }
    }
    let build = format!("crates/{krate}/build.rs");
    if let Some(text) = read(corpus, &build) {
        found.push((build, text));
    }
    found
}

// ── the verdict ─────────────────────────────────────────────────────────────

/// What the gate finds: failures, one summary line per crate and the acknowledged gaps.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Verdict {
    pub findings: Vec<String>,
    pub summary: Vec<String>,
    pub gaps: Vec<String>,
}

impl Verdict {
    fn failed(finding: String) -> Verdict {
        Verdict {
            findings: vec![finding],
            ..Verdict::default()
        }
    }
}

/// The manifests read so far, by crate.
type Manifests = BTreeMap<String, Features>;

/// What the legs of `krate` turn on in it, its defaults included; none when it has no manifest.
/// The error is an exception the script does not catch.
fn covered_by_legs(
    corpus: &Corpus,
    krate: &str,
    table: &[Leg],
    manifests: &mut Manifests,
) -> Result<Option<BTreeSet<String>>, String> {
    if !manifests.contains_key(krate) {
        let Some(text) = read(corpus, &format!("crates/{krate}/Cargo.toml")) else {
            return Ok(None);
        };
        let feats = manifest_features(&text).map_err(|e| format!("ValueError: {e}"))?;
        manifests.insert(krate.to_string(), feats);
    }
    let feats = &manifests[krate];
    let defaults = feats.get("default").cloned().unwrap_or_default();
    let mut on = closure(feats, &defaults);
    for leg in table.iter().filter(|leg| leg.package == krate) {
        let mut start = leg.features.clone();
        if !leg.no_default {
            start.extend(defaults.iter().cloned());
        }
        on.extend(closure(feats, &start));
    }
    Ok(Some(on))
}

/// Whether `text` names `feature` with neither a word character nor `-` on either side: the
/// script's `(?<![\w-])<feature>(?![\w-])`, checked by hand rather than by `pyre`, whose
/// lookarounds a backtracking engine gives up on in a large evidence file and reports as no match.
fn feature_named(text: &str, feature: &str) -> bool {
    let edge = |c: char| c == '_' || c == '-' || pyre::unicode_alnum(c);
    let mut from = 0;
    while let Some(at) = text.get(from..).and_then(|rest| rest.find(feature)) {
        let at = from + at;
        let before = text[..at].chars().next_back();
        let after = text[at + feature.len()..].chars().next();
        if !before.is_some_and(edge) && !after.is_some_and(edge) {
            return true;
        }
        from = at + text[at..].chars().next().map_or(1, char::len_utf8);
    }
    false
}

/// The verdict over a tree, its crates and its rows; the error is an exception the script does
/// not catch.
pub fn verdict(corpus: &Corpus, governed: &[&str], exempt: &Exempt) -> Result<Verdict, String> {
    let Some(legs_text) = read(corpus, LEGS_FILE) else {
        return Ok(Verdict::failed(format!(
            "{LEGS_FILE} is missing, so no feature can be held to a leg"
        )));
    };
    let table = match legs(&legs_text) {
        Ok(table) => table,
        Err(message) => return Ok(Verdict::failed(message)),
    };
    if table.is_empty() {
        return Ok(Verdict::failed(format!(
            "{LEGS_FILE} has no leg: a population held to nothing is no verdict"
        )));
    }
    let mut out = Verdict::default();
    let mut manifests = Manifests::new();
    let mut covered: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut nondefault: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for &krate in governed {
        let Some(text) = read(corpus, &format!("crates/{krate}/Cargo.toml")) else {
            out.findings
                .push(format!("{krate}: no manifest at crates/{krate}/Cargo.toml"));
            continue;
        };
        let feats = match manifest_features(&text) {
            Ok(feats) => feats,
            Err(e) => {
                out.findings.push(format!("{krate}: {e}"));
                continue;
            }
        };
        manifests.insert(krate.to_string(), feats.clone());
        if feats.is_empty() {
            out.findings.push(format!(
                "{krate}: its manifest declares no feature, so this has no input"
            ));
            continue;
        }
        let defaults = closure(&feats, &feats.get("default").cloned().unwrap_or_default());
        nondefault.insert(
            krate.to_string(),
            feats
                .keys()
                .filter(|f| !defaults.contains(*f) && *f != "default")
                .cloned()
                .collect(),
        );
        let crate_legs: Vec<&Leg> = table.iter().filter(|leg| leg.package == krate).collect();
        if crate_legs.is_empty() {
            out.findings
                .push(format!("{krate}: no leg of {LEGS_FILE} runs it"));
        }
        for leg in crate_legs {
            for name in &leg.features {
                if name.contains('/') {
                    out.findings
                        .extend(dep_feature_findings(corpus, krate, &text, name));
                } else if !feats.contains_key(name) {
                    out.findings.push(format!(
                        "{krate}: a leg names `{name}`, which the crate does not declare"
                    ));
                }
            }
        }
        let on = covered_by_legs(corpus, krate, &table, &mut manifests)?.unwrap_or_default();
        covered.insert(krate.to_string(), on);
    }

    for ((krate, feature), row) in exempt {
        let label = format!("{krate} / {feature}");
        if !KINDS.contains(&row.kind.as_str()) {
            out.findings.push(format!(
                "{label}: an exemption of kind `{}`, which is none of {}",
                row.kind,
                py_tuple(&KINDS)
            ));
            continue;
        }
        if py::strip(&row.reason).is_empty() {
            out.findings
                .push(format!("{label}: an exemption with no reason"));
        }
        if !governed.contains(&krate.as_str()) {
            out.findings.push(format!(
                "{label}: an exemption for a crate this gate does not govern"
            ));
            continue;
        }
        let Some(feats) = manifests.get(krate).cloned() else {
            continue;
        };
        if !feats.contains_key(feature) {
            out.findings.push(format!(
                "{label}: an exemption for a feature the crate does not declare; drop the row"
            ));
            continue;
        }
        if !nondefault
            .get(krate)
            .is_some_and(|names| names.contains(feature))
        {
            out.findings.push(format!(
                "{label}: an exemption for a default feature; drop the row"
            ));
            continue;
        }
        if covered.get(krate).is_some_and(|on| on.contains(feature)) {
            out.findings.push(format!(
                "{label}: a leg turns it on, so the exemption is stale; drop the row"
            ));
            continue;
        }
        if row.kind == "forward" {
            let found = forward_findings(
                corpus,
                krate,
                feature,
                &feats,
                &table,
                &mut manifests,
                &mut covered,
                exempt,
            )?;
            out.findings.extend(found);
        } else {
            out.findings
                .extend(evidence_findings(corpus, &label, feature, row));
        }
        if row.kind == "gap" {
            out.gaps.push(format!("{label}: {}", row.reason));
        }
    }

    for &krate in governed {
        let Some(names) = nondefault.get(krate) else {
            continue;
        };
        let on = covered.get(krate).cloned().unwrap_or_default();
        let excused: BTreeSet<&str> = exempt
            .keys()
            .filter(|(c, _)| c == krate)
            .map(|(_, f)| f.as_str())
            .collect();
        for feature in names {
            if on.contains(feature) || excused.contains(feature.as_str()) {
                continue;
            }
            out.findings.push(format!(
                "{krate} / {feature}: no leg of {LEGS_FILE} turns it on and no row of EXEMPT \
                 says why; add a leg whose test reads it (write the test if none does), or a row"
            ));
        }
        let kind = |k: &str| {
            exempt
                .iter()
                .filter(|((c, _), r)| c == krate && r.kind == k)
                .count()
        };
        out.summary.push(format!(
            "{krate}: {} non-default, {} turned on by a leg, {} forward, {} lane, {} gap",
            names.len(),
            names.intersection(&on).count(),
            kind("forward"),
            kind("lane"),
            kind("gap")
        ));
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn forward_findings(
    corpus: &Corpus,
    krate: &str,
    feature: &str,
    feats: &Features,
    table: &[Leg],
    manifests: &mut Manifests,
    covered: &mut BTreeMap<String, BTreeSet<String>>,
    exempt: &Exempt,
) -> Result<Vec<String>, String> {
    let label = format!("{krate} / {feature}");
    let mut out = Vec::new();
    let site = Re::new(
        &format!(r#"feature\s*=\s*"{}""#, pyre::escape(feature)),
        pyre::NONE,
    );
    for (path, text) in rust(corpus, krate) {
        for (n, line) in py::splitlines(&text).into_iter().enumerate() {
            if site.is_match(line) {
                out.push(format!(
                    "{label}: a forward, but {path}:{} reads it; a leg must turn it on",
                    n + 1
                ));
            }
        }
    }
    let mut targets: Vec<(String, String)> = Vec::new();
    for entry in feats.get(feature).map(Vec::as_slice).unwrap_or_default() {
        if entry.starts_with("dep:") {
            continue;
        }
        match entry.split_once('/') {
            Some((dep, feat)) => {
                targets.push((dep.trim_end_matches('?').to_string(), feat.to_string()))
            }
            None => targets.push((krate.to_string(), entry.clone())),
        }
    }
    if targets.is_empty() {
        out.push(format!("{label}: a forward that turns nothing on"));
    }
    for (dep, feat) in targets {
        let on = match covered.get(&dep) {
            Some(on) => on.clone(),
            None => match covered_by_legs(corpus, &dep, table, manifests)? {
                Some(on) => {
                    covered.insert(dep.clone(), on.clone());
                    on
                }
                None => {
                    out.push(format!(
                        "{label}: forwards to {dep}/{feat}, a crate with no manifest under crates/"
                    ));
                    continue;
                }
            },
        };
        if on.contains(&feat) {
            continue;
        }
        if exempt
            .get(&(dep.clone(), feat.clone()))
            .is_some_and(|row| row.kind != "gap")
        {
            continue;
        }
        out.push(format!(
            "{label}: forwards to {dep}/{feat}, which no leg of {dep} turns on"
        ));
    }
    Ok(out)
}

/// Whether `manifest` names `dep` in a table of its dependencies, of any kind or target.
fn depends_on(manifest: &str, dep: &str) -> bool {
    let key = Re::new(&format!(r"{}\s*=", pyre::escape(dep)), pyre::NONE);
    let table = Re::new(
        &format!(
            r"\[(?:target\..+\.)?(?:dev-|build-)?dependencies\.{}\]",
            pyre::escape(dep)
        ),
        pyre::NONE,
    );
    let mut in_table = false;
    for raw in py::splitlines(manifest) {
        let line = py::strip(strip_comment(raw));
        if line.starts_with('[') {
            if table.fullmatch(line).is_some() {
                return true;
            }
            in_table = DEP_TABLE.fullmatch(line).is_some();
        } else if in_table && key.match_(line).is_some() {
            return true;
        }
    }
    false
}

/// A leg's `dep/feature`: `krate` names `dep` as a dependency, and `dep`'s manifest declares
/// `feature`.
fn dep_feature_findings(corpus: &Corpus, krate: &str, manifest: &str, name: &str) -> Vec<String> {
    let (dep, feat) = name.split_once('/').unwrap_or((name, ""));
    if !depends_on(manifest, dep) {
        return vec![format!(
            "{krate}: a leg names `{name}`, but the crate names no dependency `{dep}`"
        )];
    }
    let Some(text) = read(corpus, &format!("crates/{dep}/Cargo.toml")) else {
        return vec![format!(
            "{krate}: a leg names `{name}`, a crate with no manifest under crates/"
        )];
    };
    match manifest_features(&text) {
        Err(e) => vec![format!(
            "{krate}: a leg names `{name}`, whose manifest is not read: {e}"
        )],
        Ok(declared) if !declared.contains_key(feat) => vec![format!(
            "{krate}: a leg names `{name}`, which {dep} does not declare"
        )],
        Ok(_) => Vec::new(),
    }
}

fn evidence_findings(corpus: &Corpus, label: &str, feature: &str, row: &Exemption) -> Vec<String> {
    if row.evidence.is_empty() {
        return vec![format!("{label}: a `{}` row with no evidence", row.kind)];
    }
    let mut out = Vec::new();
    let mut named = false;
    for (path, needle) in &row.evidence {
        let Some(text) = read(corpus, path) else {
            out.push(format!("{label}: its evidence {path} is missing"));
            continue;
        };
        if !text.contains(needle) {
            out.push(format!(
                "{label}: its evidence {path} no longer holds {}",
                py_str(needle)
            ));
        }
        named = named || feature_named(&text, feature);
    }
    if !named {
        out.push(format!(
            "{label}: none of its evidence names the feature, so it is evidence of something else"
        ));
    }
    out
}

/// What the script's `main` prints of a verdict.
fn render(found: &Verdict) -> Report {
    let mut report = Report::default();
    for line in &found.summary {
        report.out(format!("  nondefault-feature-legs: {line}"));
    }
    for line in &found.gaps {
        report.out(format!(
            "  nondefault-feature-legs: documented gap -- {line}"
        ));
    }
    for line in &found.findings {
        report.err(format!("nondefault-feature-legs: FAIL -- {line}"));
    }
    report.code = u8::from(!found.findings.is_empty());
    report
}

// ── the selftest ────────────────────────────────────────────────────────────

const A: &str = "[package]\nname = \"a\"\n\n[features]\ndefault = [\"x\"]  # the default\nx = []\ny = []\n# a comment between entries\nz = [\n    \"y\",\n    \"b/q\",\n]\nw = [\"b?/q\", \"dep:b\"]\n\n[dependencies]\nb = { path = \"../b\" }\n";
const B: &str = "[features]\ndefault = []\nq = []\n";

/// A table of legs of `rows`, each `package|scope|tokens|filter|handoff`.
fn legs_file(rows: &[&str]) -> String {
    row_table::legs_text(rows)
}

/// The fixture tree: crates `a` and `b`, a lane file, the legs file holding `rows` and the
/// files of `over` on top.
fn fake(rows: &[&str], over: &[(&str, &str)]) -> Corpus {
    let mut files: BTreeMap<String, String> = [
        ("crates/a/Cargo.toml", A),
        ("crates/b/Cargo.toml", B),
        ("lane.txt", "the lane runs a with feature w"),
    ]
    .iter()
    .map(|(p, t)| (p.to_string(), t.to_string()))
    .collect();
    files.insert(LEGS_FILE.to_string(), legs_file(rows));
    for (path, text) in over {
        files.insert(path.to_string(), text.to_string());
    }
    Corpus::in_memory(files)
}

fn rows_of(rows: &[(&str, &str, Exemption)]) -> Exempt {
    rows.iter()
        .map(|(c, f, e)| ((c.to_string(), f.to_string()), e.clone()))
        .collect()
}

const GOV: [&str; 1] = ["a"];
const CLEAN: [&str; 2] = ["a|hook|z,w|", "b|hook|q|"];
const NO_W: [&str; 2] = ["a|hook|z|", "b|hook|q|"];
const LANE_EVIDENCE: [(&str, &str); 1] = [("lane.txt", "the lane runs")];

fn fwd() -> Exemption {
    row("forward", "it forwards", &[])
}

fn lane() -> Exemption {
    row("lane", "a lane runs it", &LANE_EVIDENCE)
}

fn gap() -> Exemption {
    row("gap", "nothing gates it", &LANE_EVIDENCE)
}

/// The fixture's verdict; a fixture never raises.
fn judged(corpus: &Corpus, exempt: &[(&str, &str, Exemption)]) -> Verdict {
    verdict(corpus, &GOV, &rows_of(exempt)).unwrap_or_else(Verdict::failed)
}

fn any_says(found: &Verdict, needle: &str) -> bool {
    found.findings.iter().any(|f| f.contains(needle))
}

/// One check of the selftest: its name and what was seen, when it does not hold.
fn expect(failures: &mut Vec<String>, name: &str, ok: bool, detail: String) {
    if !ok {
        failures.push(format!("{name}: {detail}"));
    }
}

/// The script's `selftest` failure lines.
fn selftest_failures() -> Vec<String> {
    let mut failures = Vec::new();
    let strings = |items: &[&str]| -> Vec<String> { items.iter().map(|s| s.to_string()).collect() };

    let feats = manifest_features(A).unwrap_or_default();
    let names: Vec<&str> = feats.keys().map(String::as_str).collect();
    expect(
        &mut failures,
        "features read",
        names == ["default", "w", "x", "y", "z"],
        format!("{feats:?}"),
    );
    expect(
        &mut failures,
        "a list over lines",
        feats.get("z") == Some(&strings(&["y", "b/q"])),
        format!("{:?}", feats.get("z")),
    );
    let closed = closure(&feats, &strings(&["z"]));
    let want: BTreeSet<String> = strings(&["y", "z"]).into_iter().collect();
    expect(
        &mut failures,
        "closure stays in the crate",
        closed == want,
        format!("{closed:?}"),
    );
    if manifest_features("[features]\nx = \"not a list\"\n").is_ok() {
        failures.push("a key that is no list is refused: it was read".to_string());
    }

    let leg = |package: &str, features: &[&str], no_default: bool| Leg {
        package: package.to_string(),
        features: strings(features),
        no_default,
    };
    let table = legs(&legs_file(&["a|hook|z,w|mod::", "b|hook|q|"])).unwrap_or_default();
    expect(
        &mut failures,
        "a leg's features are its token rows",
        table.first() == Some(&leg("a", &["w", "z"], false)),
        format!("{table:?}"),
    );
    let flagged = legs(&legs_file(&["a|hook|-default,y|"])).unwrap_or_default();
    expect(
        &mut failures,
        "-default is a flag",
        flagged.first().is_some_and(|l| l.no_default),
        String::new(),
    );
    let env_leg = legs(&legs_file(&["a|lane|@env:WZ_X_ALLOWS_ON=off,y|"])).unwrap_or_default();
    expect(
        &mut failures,
        "an @env: token is no feature",
        env_leg.first() == Some(&leg("a", &["y"], false)),
        format!("{env_leg:?}"),
    );

    let found = judged(&fake(&CLEAN, &[]), &[]);
    expect(
        &mut failures,
        "the clean tree passes",
        found.findings.is_empty(),
        format!("{:?}", found.findings),
    );
    expect(
        &mut failures,
        "the summary counts",
        found.summary == ["a: 3 non-default, 3 turned on by a leg, 0 forward, 0 lane, 0 gap"],
        format!("{:?}", found.summary),
    );

    let found = judged(&fake(&["a|hook|y|", "b|hook|q|"], &[]), &[]);
    expect(
        &mut failures,
        "a feature in no leg fails",
        any_says(&found, "a / z") && any_says(&found, "a / w"),
        format!("{:?}", found.findings),
    );
    expect(
        &mut failures,
        "a covered one does not",
        !any_says(&found, "a / y:"),
        format!("{:?}", found.findings),
    );

    let found = judged(&fake(&["a|hook|z,w,nope|"], &[]), &[]);
    expect(
        &mut failures,
        "a leg naming an undeclared feature fails",
        any_says(&found, "`nope`"),
        format!("{:?}", found.findings),
    );

    let found = judged(&fake(&["a|hook|z,w,b/q|", "b|hook|q|"], &[]), &[]);
    expect(
        &mut failures,
        "a dependency's declared feature passes",
        found.findings.is_empty(),
        format!("{:?}", found.findings),
    );
    let found = judged(&fake(&["a|hook|z,w,b/nope|", "b|hook|q|"], &[]), &[]);
    expect(
        &mut failures,
        "a dependency's undeclared feature fails",
        any_says(&found, "`b/nope`"),
        format!("{:?}", found.findings),
    );
    let found = judged(&fake(&["a|hook|z,w,c/q|", "b|hook|q|"], &[]), &[]);
    expect(
        &mut failures,
        "a crate it does not depend on fails",
        any_says(&found, "`c/q`"),
        format!("{:?}", found.findings),
    );
    expect(
        &mut failures,
        "a dev table names a dependency",
        depends_on("[dev-dependencies]\nb = \"1\"\n", "b"),
        String::new(),
    );
    expect(
        &mut failures,
        "a dependency's own table names it",
        depends_on("[dependencies.b]\npath = \"../b\"\n", "b"),
        String::new(),
    );
    expect(
        &mut failures,
        "a feature list names none",
        !depends_on("[features]\nb = []\n", "b"),
        String::new(),
    );

    let found = judged(&fake(&[], &[]), &[]);
    expect(
        &mut failures,
        "an empty table fails",
        any_says(&found, "no leg"),
        format!("{:?}", found.findings),
    );

    let found = judged(&fake(&NO_W, &[]), &[("a", "w", fwd())]);
    expect(
        &mut failures,
        "a forward whose target a leg turns on passes",
        found.findings.is_empty(),
        format!("{:?}", found.findings),
    );
    let found = judged(
        &fake(&["a|hook|y|"], &[]),
        &[("a", "z", fwd()), ("a", "w", fwd())],
    );
    expect(
        &mut failures,
        "a forward whose target no leg turns on fails",
        any_says(&found, "forwards to b/q"),
        format!("{:?}", found.findings),
    );
    let sited = fake(
        &NO_W,
        &[(
            "crates/a/src/lib.rs",
            "#[cfg(feature = \"w\")]\nfn f() {}\n",
        )],
    );
    let found = judged(&sited, &[("a", "w", fwd())]);
    expect(
        &mut failures,
        "a forward the sources read fails",
        any_says(&found, "crates/a/src/lib.rs:1"),
        format!("{:?}", found.findings),
    );

    let found = judged(&fake(&NO_W, &[]), &[("a", "w", lane())]);
    expect(
        &mut failures,
        "a lane row whose evidence holds passes",
        found.findings.is_empty(),
        format!("{:?}", found.findings),
    );
    let found = judged(
        &fake(&NO_W, &[("lane.txt", "the lane runs a")]),
        &[("a", "w", lane())],
    );
    expect(
        &mut failures,
        "evidence that names no feature fails",
        any_says(&found, "names the feature"),
        format!("{:?}", found.findings),
    );
    let found = judged(&fake(&NO_W, &[("lane.txt", "w")]), &[("a", "w", lane())]);
    expect(
        &mut failures,
        "a needle that moved fails",
        any_says(&found, "no longer holds"),
        format!("{:?}", found.findings),
    );
    let found = judged(&fake(&NO_W, &[]), &[("a", "w", row("lane", "r", &[]))]);
    expect(
        &mut failures,
        "a lane row with no evidence fails",
        any_says(&found, "no evidence"),
        format!("{:?}", found.findings),
    );

    let found = judged(&fake(&NO_W, &[]), &[("a", "w", gap())]);
    expect(
        &mut failures,
        "a gap passes and is printed",
        found.findings.is_empty() && found.gaps.len() == 1,
        format!("{found:?}"),
    );

    let found = judged(&fake(&CLEAN, &[]), &[("a", "w", lane())]);
    expect(
        &mut failures,
        "a row for a feature a leg turns on is stale",
        any_says(&found, "stale"),
        format!("{:?}", found.findings),
    );
    let found = judged(
        &fake(&CLEAN, &[]),
        &[("a", "gone", row("lane", "r", &LANE_EVIDENCE))],
    );
    expect(
        &mut failures,
        "a row for an undeclared feature fails",
        any_says(&found, "does not declare"),
        format!("{:?}", found.findings),
    );
    let found = judged(
        &fake(&CLEAN, &[]),
        &[("a", "x", row("lane", "r", &LANE_EVIDENCE))],
    );
    expect(
        &mut failures,
        "a row for a default fails",
        any_says(&found, "default feature"),
        format!("{:?}", found.findings),
    );
    let found = judged(&fake(&NO_W, &[]), &[("a", "w", row("maybe", "r", &[]))]);
    expect(
        &mut failures,
        "an unknown kind fails",
        any_says(&found, "none of"),
        format!("{:?}", found.findings),
    );

    let found = judged(&fake(&["a|hook|-default,y,z,w|", "b|hook|q|"], &[]), &[]);
    expect(
        &mut failures,
        "a -default leg still covers what it names",
        found.findings.is_empty(),
        format!("{:?}", found.findings),
    );
    failures
}

fn selftest() -> Report {
    let failures = selftest_failures();
    let mut report = Report::default();
    for line in &failures {
        report.err(format!("nondefault-feature-legs selftest FAIL: {line}"));
    }
    if !failures.is_empty() {
        report.code = 1;
        return report;
    }
    report.out("nondefault-feature-legs selftest: ok");
    report
}

// ── the command line ────────────────────────────────────────────────────────

const CLI: Cli = Cli::new(&[
    Arg::flag(&["--check"], "check").help("hold the tree (the default)"),
    Arg::flag(&["--selftest"], "selftest").help("hold this file's own rules"),
])
.description("R4607 (no register item) -- every non-default feature of the engine and session crates is turned")
.groups(&[
    Group {
        dests: &["check", "selftest"],
        required: false,
    },
]);

/// The gate.
pub struct NondefaultFeatureLegsGate;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &NondefaultFeatureLegsGate;

impl Gate for NondefaultFeatureLegsGate {
    fn origin(&self) -> Origin {
        Origin::Script("scripts/lib/nondefault_feature_legs_gate.py")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn check(&self, cx: &Context) -> Report {
        let corpus = match cx.corpus() {
            Ok(corpus) => corpus,
            Err(e) => return Report::refused(format!("nondefault-feature-legs: {e}")),
        };
        let loaded = read(corpus, SCRIPT)
            .ok_or_else(|| format!("{SCRIPT} is missing, so no table of its rows is read"))
            .and_then(|source| tables(&source));
        let (governed, exempt) = match loaded {
            Ok(found) => found,
            Err(why) => return Report::refused(format!("nondefault-feature-legs: {why}")),
        };
        let governed: Vec<&str> = governed.iter().map(String::as_str).collect();
        match verdict(corpus, &governed, &exempt) {
            Ok(found) => render(&found),
            Err(raised) => Report::refused(raised),
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let prog = prog(self);
        let args = match CLI.parse(prog, argv) {
            Ok(args) => args,
            Err(stop) => return stop.into(),
        };
        if args.flag("selftest") {
            selftest()
        } else {
            self.check(cx)
        }
    }

    fn cli(&self) -> Cli {
        CLI
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "nondefault_feature_legs_gate");
    }

    fn argv(args: &[&str]) -> Vec<String> {
        args.iter().map(|a| a.to_string()).collect()
    }

    #[test]
    fn the_selftest_holds_and_says_so() {
        assert_eq!(selftest_failures(), Vec::<String>::new());
        let report = selftest();
        assert_eq!(
            (report.code, report.stdout.as_str(), report.stderr.as_str()),
            (0, "nondefault-feature-legs selftest: ok\n", "")
        );
    }

    #[test]
    fn the_readers_refuse_what_they_cannot_read() {
        assert_eq!(
            manifest_features("[features]\nx = \"s\"\ny = []\n"),
            Err("[features] keys read as no list: ['x']".to_string())
        );
        assert_eq!(
            manifest_features("[package]\nname = \"p\"\n"),
            Ok(Features::new())
        );
        // Red if a table of legs out of the form is read rather than refused in its words.
        assert_eq!(
            legs("# legs\n\n\"a:*:0\" = \"a|hook\"\n"),
            Err("the leg 'a:*:0' is not `package|scope|filter|handoff`: 'a|hook'".to_string())
        );
        assert_eq!(
            legs("LEGS=(\n)\n"),
            Err("line 1: the header holds only comment lines, ended by a blank line".to_string())
        );
        // A comment's quote does not open a string, and a `#` inside one is kept.
        assert_eq!(strip_comment("a = [\"x#y\"] # c"), "a = [\"x#y\"] ");
    }

    #[test]
    fn a_hyphenated_name_is_matched_whole() {
        assert!(feature_named("the os-zephyr arm", "os-zephyr"));
        assert!(!feature_named("os-zephyr-x", "os-zephyr"));
        assert!(!feature_named("xos-zephyr", "os-zephyr"));
        assert!(depends_on("[dependencies]\nwz-x = \"1\"\n", "wz-x"));
        assert!(depends_on(
            "[target.'cfg(unix)'.dependencies.wz-x]\npath = \"x\"\n",
            "wz-x"
        ));
        assert!(!depends_on("[dependencies]\nwz-xy = \"1\"\n", "wz-x"));
        let found = judged(
            &fake(
                &NO_W,
                &[(
                    "crates/a/src/x/y.rs",
                    "fn f() {}\n#[cfg(feature = \"w\")]\nfn g() {}\n",
                )],
            ),
            &[("a", "w", fwd())],
        );
        assert_eq!(
            found.findings,
            vec![
                "a / w: a forward, but crates/a/src/x/y.rs:2 reads it; a leg must turn it on"
                    .to_string()
            ]
        );
    }

    #[test]
    fn the_report_prints_summary_gaps_and_failures_on_their_streams() {
        let found = judged(&fake(&["a|hook|y|"], &[]), &[("a", "w", gap())]);
        let report = render(&found);
        assert_eq!(report.code, 1);
        assert_eq!(
            report.stdout,
            concat!(
                "  nondefault-feature-legs: a: 3 non-default, 1 turned on by a leg, 0 forward, ",
                "0 lane, 1 gap\n",
                "  nondefault-feature-legs: documented gap -- a / w: nothing gates it\n",
            )
        );
        assert_eq!(
            report.stderr,
            concat!(
                "nondefault-feature-legs: FAIL -- a / z: no leg of ",
                "scripts/lib/nondefault_test_legs.toml turns it on and no row of EXEMPT says why; ",
                "add a leg whose test reads it (write the test if none does), or a row\n",
            )
        );
        let clean = render(&judged(&fake(&CLEAN, &[]), &[]));
        assert_eq!((clean.code, clean.stderr.as_str()), (0, ""));
    }

    #[test]
    fn a_missing_table_fails_and_an_unreadable_forward_target_raises() {
        let bare = Corpus::in_memory([("crates/a/Cargo.toml", A)]);
        assert_eq!(
            judged(&bare, &[]).findings,
            vec![format!(
                "{LEGS_FILE} is missing, so no feature can be held to a leg"
            )]
        );
        let broken = fake(
            &["a|hook|z|"],
            &[("crates/b/Cargo.toml", "[features]\nx = \"s\"\n")],
        );
        assert_eq!(
            verdict(&broken, &GOV, &rows_of(&[("a", "w", fwd())])),
            Err("ValueError: [features] keys read as no list: ['x']".to_string())
        );
        let unknown = judged(&fake(&CLEAN, &[]), &[("c", "w", fwd())]);
        assert_eq!(
            unknown.findings,
            vec!["c / w: an exemption for a crate this gate does not govern".to_string()]
        );
    }

    const TABLES: &str = "GOVERNED: tuple[str, ...] = (\"a\", \"b\")\n\nEXEMPT: dict = {\n    (\"a\", \"w\"): Exemption(\n        \"forward\",\n        \"it \"\n        \"forwards\",\n    ),\n    # a lane\n    (\"b\", \"v\"): Exemption(\"lane\", \"r\", ((\"lane.txt\", \"the lane runs\"),)),\n}\n";

    #[test]
    fn the_tables_are_read_from_the_scripts_syntax() {
        let (governed, rows) = tables(TABLES).unwrap();
        // Red if a row, its joined reason or its evidence is read otherwise than the script says.
        assert_eq!(governed, ["a", "b"]);
        assert_eq!(
            rows,
            rows_of(&[
                ("a", "w", row("forward", "it forwards", &[])),
                ("b", "v", row("lane", "r", &LANE_EVIDENCE)),
            ])
        );
        let refused = tables(&TABLES.replace("Exemption(\"lane\"", "Other(\"lane\""));
        assert!(refused
            .unwrap_err()
            .contains("which is no Exemption(kind, reason[, evidence])"));
        assert!(tables("GOVERNED = ()\n")
            .unwrap_err()
            .contains("EXEMPT is not assigned"));
    }

    #[test]
    fn the_rows_of_the_tree_are_the_scripts() {
        #[expect(
            clippy::disallowed_methods,
            reason = "the test reads the script this repository keeps, in no run of a gate"
        )]
        let source = std::fs::read_to_string(crate::gate::this_repository().join(SCRIPT))
            .expect("the script");
        let (governed, rows) = tables(&source).unwrap();
        // Red if the script's rows stop reading as the port reads them.
        assert!(rows.len() >= 12, "{}", rows.len());
        assert!(rows.values().any(|r| r.kind == "forward"));
        assert!(rows.keys().all(|(c, _)| governed.contains(c)));
    }

    #[test]
    fn the_command_line_is_the_scripts_argparse() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let gate = NondefaultFeatureLegsGate;
        let help = gate.main(&cx, &argv(&["-h"]));
        assert_eq!(
            (help.code, help.stdout.as_str()),
            (
                0,
                concat!(
                    "usage: nondefault_feature_legs_gate.py [-h] [--check | --selftest]\n",
                    "\n",
                    "R4607 (no register item) -- every non-default feature of the engine and\n",
                    "session crates is turned\n",
                    "\n",
                    "options:\n",
                    "  -h, --help  show this help message and exit\n",
                    "  --check     hold the tree (the default)\n",
                    "  --selftest  hold this file's own rules\n",
                )
            )
        );
        let both = gate.main(&cx, &argv(&["--check", "--selftest"]));
        assert_eq!(both.code, 2);
        assert_eq!(
            both.stderr,
            concat!(
                "usage: nondefault_feature_legs_gate.py [-h] [--check | --selftest]\n",
                "nondefault_feature_legs_gate.py: error: argument --selftest: not allowed with ",
                "argument --check\n",
            )
        );
        let bogus = gate.main(&cx, &argv(&["--bogus"]));
        assert_eq!(bogus.code, 2);
        assert!(bogus
            .stderr
            .ends_with("error: unrecognized arguments: --bogus\n"));
        let selftest = gate.main(&cx, &argv(&["--self"]));
        assert_eq!(selftest.code, 0);
        let twice = gate.main(&cx, &argv(&["--check", "--check"]));
        assert_eq!(twice.code, 1);
        assert!(twice.stderr.starts_with("nondefault-feature-legs: "));
    }

    #[test]
    fn a_feature_named_deep_in_a_large_evidence_file_is_found() {
        // A file this size is past what a backtracking lookaround gives up on.
        let big = format!("{}--features tls-mbedtls\n", "x\n".repeat(1_000_000));
        assert!(feature_named(&big, "tls-mbedtls"));
        assert!(feature_named("(tls-mbedtls)", "tls-mbedtls"));
        assert!(feature_named("tls-mbedtls-x tls-mbedtls", "tls-mbedtls"));
        for named_otherwise in [
            "tls-mbedtls-x",
            "atls-mbedtls",
            "-tls-mbedtls",
            "tls-mbedtls_",
        ] {
            assert!(
                !feature_named(named_otherwise, "tls-mbedtls"),
                "{named_otherwise}"
            );
        }
    }
}
