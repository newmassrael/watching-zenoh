// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `analysis-surface-config-free`: the two analysis surfaces (the command line and the C ABI)
//! do not reach configuration, derived by four arms (binding, closure, copy, vocabulary).
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! analysis_surface_config_free`. It is the port of the script of the same name, whose output it
//! gave byte for byte; that script is deleted, and the rule is this file's. The surfaces' sources,
//! their flags and symbols and the `NO_REACH_PATH` table are the parity gate's port
//! ([`crate::gates::analysis_surface_parity`]).
//!
//! # The rule
//!
//! The two analysis surfaces, the command line (`wz-analyze`) and the C ABI (`wz-capi-dissect`), do
//! not reach configuration, and that is derived rather than written. Four arms each read a
//! population that must be non-empty: the bindings each surface's source names, the closure of
//! crates it depends on, the copies of configuration it could hold, and the configuration
//! vocabulary in its flags and symbols. A surface that reaches configuration by any of them
//! contradicts the `NO_REACH_PATH` entry of the parity gate and is a finding.
//!
//! # Differences from the script
//! 1. The tracked population (`git ls-files`) is the corpus's: a work tree's untracked files git
//!    does not ignore are in it too.
//! 2. A surface source that cannot be read, and a `cargo metadata` whose output is no JSON, are
//!    one-line refusals (exit 1) where the script dies with a traceback (exit 1).

use std::collections::BTreeSet;
use std::sync::LazyLock;

use serde_json::Value;
use wz_corpus::argparse::{Arg, Cli};
use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

use crate::gate::{prog, Context, Gate, Origin, Reads, Report};
use crate::gates::analysis_surface_parity::{capi_symbols, cli_flags, CAPI, CLI, NO_REACH_PATH};
use crate::text::py_str_list;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: true,
    paths: &[""],
    env: &[],
    outside: &[],
};

/// What a run of the selftest alone reads (`Gate::selftest_reads`), as its run over this
/// repository traces it.
pub const SELFTEST_READS: Reads = Reads {
    graph: false,
    paths: &[],
    env: &[],
    outside: &[],
};

const NAME: &str = "analysis-surface-config-free";
const KEYS_CONST: &str = "HONOURED_CONFIG_KEYS";

static DEFINES: LazyLock<Re> =
    LazyLock::new(|| Re::new(&format!(r"pub const {KEYS_CONST}\s*:"), pyre::NONE));
static KEYS_BODY: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        &format!(r"pub const {KEYS_CONST}\s*:\s*&\[&str\]\s*=\s*&\[(.*?)\n\];"),
        pyre::S,
    )
});
static LINE_COMMENT: LazyLock<Re> = LazyLock::new(|| Re::new(r"//[^\n]*", pyre::NONE));
static QUOTED: LazyLock<Re> = LazyLock::new(|| Re::new(r#""([^"]+)""#, pyre::NONE));

const CLI_TABLE: Cli = Cli::new(&[Arg::flag(&["--selftest"], "selftest")
    .help("drive every arm with a fixture that must make it red")])
.description("derive that the two analysis consumption surfaces do not reach configuration");

/// A derivation that cannot be made. Never a silent pass.
type Fatal = String;

/// Whether `path` is one `git ls-files 'crates/**/*.rs'` lists: git's default pathspec is an
/// `fnmatch` whose `*` crosses `/`, so the pattern wants one more `/` below `crates/`.
fn crate_rust_source(path: &str) -> bool {
    path.strip_prefix("crates/")
        .and_then(|rest| rest.strip_suffix(".rs"))
        .is_some_and(|middle| middle.contains('/'))
}

/// The text of a tracked file as `read_text(errors="replace")` gives it.
fn read(corpus: &Corpus, path: &str) -> Result<Option<String>, Fatal> {
    corpus
        .text(path)
        .map(|t| t.map(py::universal_newlines))
        .map_err(|e| e.to_string())
}

/// The one tracked path defining the honoured-key list.
pub fn config_ssot(sources: &[(String, String)]) -> Result<String, Fatal> {
    let mut definers: Vec<&str> = sources
        .iter()
        .filter(|(_, text)| DEFINES.search(text).is_some())
        .map(|(path, _)| path.as_str())
        .collect();
    definers.sort();
    if definers.len() != 1 {
        return Err(format!(
            "expected exactly ONE tracked definition of {KEYS_CONST}, found {}: {}. Zero means the configuration SSOT moved and this derivation is aimed at nothing; more than one IS the second copy the door in wz-capi-c exists to remove.",
            definers.len(),
            py_str_list(&definers)
        ));
    }
    Ok(definers[0].to_string())
}

/// The key literals of the const's own body, comments stripped.
pub fn honoured_keys(ssot_text: &str) -> Result<Vec<String>, Fatal> {
    let Some(body) = KEYS_BODY.search(ssot_text) else {
        return Err(format!(
            "{KEYS_CONST} is defined but its list body did not parse. A key population read from nothing is not a population."
        ));
    };
    Ok(QUOTED.findall(&LINE_COMMENT.sub(body.g(1), |_| String::new())))
}

/// Every string literal of Rust or C source, comments excluded: a scanner, so a literal that
/// holds `//` does not cut its line.
pub fn string_literals(text: &str) -> Vec<String> {
    let t: Vec<char> = text.chars().collect();
    let n = t.len();
    let starts = |at: usize, s: &str| {
        s.chars()
            .enumerate()
            .all(|(k, c)| t.get(at + k) == Some(&c))
    };
    let mut out = Vec::new();
    let mut i = 0;
    while i < n {
        let ch = t[i];
        if ch == '/' && i + 1 < n && t[i + 1] == '/' {
            i = match t[i..].iter().position(|&c| c == '\n') {
                Some(k) => i + k + 1,
                None => n,
            };
            continue;
        }
        if ch == '/' && i + 1 < n && t[i + 1] == '*' {
            let mut depth = 1;
            i += 2;
            while i < n && depth > 0 {
                if starts(i, "/*") {
                    depth += 1;
                    i += 2;
                } else if starts(i, "*/") {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            continue;
        }
        if ch == 'r' && (i == 0 || !(py::is_alnum(t[i - 1]) || t[i - 1] == '_')) {
            let mut j = i + 1;
            while j < n && t[j] == '#' {
                j += 1;
            }
            if j < n && t[j] == '"' {
                let fence: String = std::iter::once('"')
                    .chain(std::iter::repeat_n('#', j - i - 1))
                    .collect();
                let Some(end) = (j + 1..n).find(|&k| starts(k, &fence)) else {
                    break;
                };
                out.push(t[j + 1..end].iter().collect());
                i = end + fence.chars().count();
                continue;
            }
        }
        if ch == '"' {
            let mut j = i + 1;
            let mut buf = String::new();
            while j < n {
                if t[j] == '\\' {
                    j += 2;
                    continue;
                }
                if t[j] == '"' {
                    break;
                }
                buf.push(t[j]);
                j += 1;
            }
            out.push(buf);
            i = j + 1;
            continue;
        }
        i += 1;
    }
    out
}

/// A workspace member: its directory name and its edges, `(dependency, kind)`.
pub type Member = (String, Vec<(String, String)>);

/// The workspace members, by name, in cargo's order; a name given twice keeps its first place
/// and its last value, as a dict does.
pub type Members = Vec<(String, Member)>;

fn member<'m>(members: &'m Members, name: &str) -> Option<&'m Member> {
    members.iter().find(|(n, _)| n == name).map(|(_, m)| m)
}

/// Python's truth of a JSON value.
fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
    }
}

/// The workspace members of a `cargo metadata` payload.
pub fn parse_metadata(payload: &Value) -> Members {
    let mut out: Members = Vec::new();
    let packages = payload.get("packages").and_then(Value::as_array);
    for package in packages.into_iter().flatten() {
        let name = package.get("name");
        let manifest = package.get("manifest_path");
        if !truthy(name) || !truthy(manifest) {
            continue;
        }
        let (Some(name), Some(manifest)) = (
            name.and_then(Value::as_str),
            manifest.and_then(Value::as_str),
        ) else {
            continue;
        };
        let edges = package
            .get("dependencies")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|dep| truthy(dep.get("name")))
            .map(|dep| {
                let kind = dep
                    .get("kind")
                    .filter(|k| truthy(Some(k)))
                    .and_then(Value::as_str)
                    .unwrap_or("normal");
                let name = dep.get("name").and_then(Value::as_str).unwrap_or_default();
                (name.to_string(), kind.to_string())
            })
            .collect();
        let directory = py::basename(&py::dirname(manifest)).to_string();
        match out.iter_mut().find(|(n, _)| n == name) {
            Some(slot) => slot.1 = (directory, edges),
            None => out.push((name.to_string(), (directory, edges))),
        }
    }
    out
}

fn manifests(corpus: &Corpus) -> Result<Members, Fatal> {
    let run = corpus
        .cargo_metadata(
            "crates",
            &["--no-deps", "--format-version", "1", "--offline"],
        )
        .map_err(|e| e.to_string())?;
    if run.code != Some(0) {
        return Err(format!(
            "`cargo metadata` failed, so the dependency closure has no input:\n{}",
            py::strip(&run.stderr)
        ));
    }
    let members = parse_metadata(run.json()?);
    if members.is_empty() {
        return Err("`cargo metadata` reported no workspace members. A closure over an empty workspace is empty, and empty reads as clean.".to_string());
    }
    Ok(members)
}

/// The transitive dependency closure of `root`: the root's dev edges count, a dependency's do
/// not.
pub fn closure(members: &Members, root: &str) -> BTreeSet<String> {
    let mut seen = BTreeSet::new();
    let mut stack = vec![(root.to_string(), true)];
    while let Some((name, is_root)) = stack.pop() {
        let Some((_, edges)) = member(members, &name) else {
            continue;
        };
        for (dep, kind) in edges {
            if kind == "dev" && !is_root {
                continue;
            }
            if seen.insert(dep.clone()) {
                stack.push((dep.clone(), false));
            }
        }
    }
    seen
}

/// The declaration in `NO_REACH_PATH` this derivation underwrites.
pub fn arm_binding(no_reach: &[(u32, &str)], ssot_rel: &str) -> (Vec<String>, Option<u32>) {
    let mut naming: Vec<u32> = no_reach
        .iter()
        .filter(|(_, reason)| reason.contains(ssot_rel))
        .map(|(number, _)| *number)
        .collect();
    naming.sort();
    if naming.len() == 1 {
        return (Vec::new(), Some(naming[0]));
    }
    if naming.is_empty() {
        return (
            vec![format!(
                "BINDING: no NO_REACH_PATH entry names `{ssot_rel}` any more. This derivation was written to hold up that entry's reason; with the entry gone, whether the analysis surfaces may reach configuration is an open decision again and somebody must make it -- either restore the entry naming the file, or retire this gate with the verdict written down."
            )],
            None,
        );
    }
    let numbers: Vec<String> = naming.iter().map(u32::to_string).collect();
    (
        vec![format!(
            "BINDING: {} NO_REACH_PATH entries name `{ssot_rel}` ([{}]). One fact under two labels is what that table's own reasons refuse; only one number may rest on this file.",
            naming.len(),
            numbers.join(", ")
        )],
        None,
    )
}

/// The package owning configuration must be unreachable from each surface.
pub fn arm_closure(members: &Members, surfaces: &[(String, String)], owner: &str) -> Vec<String> {
    let mut sorted: Vec<&(String, String)> = surfaces.iter().collect();
    sorted.sort();
    let mut findings = Vec::new();
    for (label, package) in sorted {
        if member(members, package).is_none() {
            findings.push(format!(
                "CLOSURE: the {label} surface's package `{package}` is not a workspace member. A closure computed over a package that is not there is empty, and empty reads as clean."
            ));
            continue;
        }
        if closure(members, package).contains(owner) {
            findings.push(format!(
                "CLOSURE: `{package}` ({label}) reaches `{owner}`, which owns the configuration SSOT. The declaration that this surface neither reads nor writes configuration no longer follows from the manifests."
            ));
        }
    }
    findings
}

/// The string literals of each source of each surface: `(label, [(path, literals)])`.
pub type SurfaceLiterals = Vec<(String, SourceLiterals)>;
/// `[(path, string literals)]` of one surface's sources.
pub type SourceLiterals = Vec<(String, Vec<String>)>;

/// No honoured key spelled inside a surface, and the scanner alive: `(findings, keys set aside,
/// control hits)`.
pub fn arm_copy(
    keys: &[String],
    surface_literals: &SurfaceLiterals,
    control: &[Vec<String>],
) -> (Vec<String>, Vec<String>, usize) {
    let aside: Vec<String> = keys.iter().filter(|k| !k.contains('/')).cloned().collect();
    let usable: Vec<&String> = keys.iter().filter(|k| k.contains('/')).collect();
    let mut findings = Vec::new();
    if usable.is_empty() {
        findings.push("COPY: no honoured key is path-shaped, so this arm has nothing it can recognise. A population of zero reports green.".to_string());
        return (findings, aside, 0);
    }
    let mut surfaces: Vec<&(String, SourceLiterals)> = surface_literals.iter().collect();
    surfaces.sort_by(|a, b| a.0.cmp(&b.0));
    for (label, sources) in surfaces {
        let mut sources: Vec<&(String, Vec<String>)> = sources.iter().collect();
        sources.sort_by(|a, b| a.0.cmp(&b.0));
        for (path, literals) in sources {
            let mut spelled: Vec<&str> = usable
                .iter()
                .filter(|key| literals.iter().any(|lit| lit.contains(key.as_str())))
                .map(|key| key.as_str())
                .collect();
            spelled.sort();
            if !spelled.is_empty() {
                findings.push(format!(
                    "COPY: {path} ({label}) spells {} honoured config key(s) -- {}. A copied key list is a configuration reader that depends on nothing, which is precisely the reach the closure arm cannot see.",
                    spelled.len(),
                    py_str_list(&spelled[..spelled.len().min(3)])
                ));
            }
        }
    }
    let hits = control
        .iter()
        .filter(|literals| {
            literals
                .iter()
                .any(|lit| usable.iter().any(|key| lit.contains(key.as_str())))
        })
        .count();
    if hits == 0 {
        findings.push("COPY CONTROL: not one tracked file outside the SSOT spells an honoured key. The scanner has stopped recognising key literals, so its silence about the surfaces is worth nothing.".to_string());
    }
    (findings, aside, hits)
}

/// Neither surface's own published vocabulary names configuration.
pub fn arm_vocab(word: &str, symbols: &BTreeSet<String>, flags: &BTreeSet<String>) -> Vec<String> {
    let mut findings = Vec::new();
    if symbols.is_empty() {
        findings.push("VOCAB: the C ABI reported no doors at all. A surface read from nothing carries no word, which is not the same as carrying none.".to_string());
    }
    if flags.is_empty() {
        findings.push(
            "VOCAB: the command line reported no flags at all, so the same reading holds for it."
                .to_string(),
        );
    }
    let named: Vec<&String> = symbols.iter().filter(|s| s.contains(word)).collect();
    if !named.is_empty() {
        findings.push(format!(
            "VOCAB: the C ABI publishes {}, which name `{word}`. A configuration door on the analysis surface contradicts the declaration that the surface does not reach configuration -- wz-capi-c is where such a door belongs (R2172, item 548).",
            py_str_list(&named)
        ));
    }
    let flagged: Vec<&String> = flags.iter().filter(|f| f.contains(word)).collect();
    if !flagged.is_empty() {
        findings.push(format!(
            "VOCAB: the command line publishes {}, which name `{word}`, on the same argument as the line above.",
            py_str_list(&flagged)
        ));
    }
    findings
}

/// The directory of a `crates/<dir>/...` path: `Path(p).parts[1]`.
fn crate_dir(path: &str) -> &str {
    path.split('/').nth(1).unwrap_or_default()
}

/// The gate's run over the tree.
pub fn run(corpus: &Corpus) -> Result<Report, Fatal> {
    let mut rust: Vec<(String, String)> = Vec::new();
    for (path, entry) in corpus.entries_in(&["crates/**/*.rs"]) {
        if !entry.is_blob() || !crate_rust_source(path) {
            continue;
        }
        if let Some(text) = read(corpus, path)? {
            rust.push((path.clone(), text));
        }
    }
    let ssot_rel = config_ssot(&rust)?;
    let ssot_text = rust
        .iter()
        .find(|(p, _)| *p == ssot_rel)
        .map(|(_, t)| t.as_str())
        .unwrap_or_default();
    let keys = honoured_keys(ssot_text)?;
    let owner_dir = crate_dir(&ssot_rel);
    let members = manifests(corpus)?;
    let Some(owner) = members
        .iter()
        .find(|(_, (directory, _))| directory == owner_dir)
        .map(|(name, _)| name.clone())
    else {
        return Err(format!(
            "no workspace member lives in `crates/{owner_dir}`, which is where the configuration SSOT `{ssot_rel}` sits. The closure arm has no subject."
        ));
    };

    let mut surfaces: Vec<(String, String)> = Vec::new();
    for (label, source) in [("command line", CLI), ("C ABI", CAPI)] {
        let directory = crate_dir(source);
        let package = members
            .iter()
            .find(|(_, (d, _))| d == directory)
            .map_or(directory, |(name, _)| name.as_str());
        surfaces.push((label.to_string(), package.to_string()));
    }

    let mut surface_literals: SurfaceLiterals = Vec::new();
    for (label, package) in &surfaces {
        let Some((directory, _)) = member(&members, package) else {
            continue;
        };
        let prefix = format!("crates/{directory}/");
        let mut sources = Vec::new();
        for (path, entry) in corpus.entries_in(&[format!("{prefix}**")]) {
            if !entry.is_blob() || !path.starts_with(&prefix) {
                continue;
            }
            let name = py::basename(path);
            let suffix = name.rfind('.').filter(|&k| k > 0).map(|k| &name[k..]);
            if !matches!(suffix, Some(".rs" | ".h" | ".c")) {
                continue;
            }
            if let Some(text) = read(corpus, path)? {
                sources.push((path.clone(), string_literals(&text)));
            }
        }
        surface_literals.push((label.clone(), sources));
    }
    let surface_paths: BTreeSet<&str> = surface_literals
        .iter()
        .flat_map(|(_, sources)| sources.iter().map(|(p, _)| p.as_str()))
        .collect();
    let control: Vec<Vec<String>> = rust
        .iter()
        .filter(|(path, _)| *path != ssot_rel && !surface_paths.contains(path.as_str()))
        .map(|(_, text)| string_literals(text))
        .collect();

    let stem = py::basename(&ssot_rel);
    let stem = stem
        .rfind('.')
        .filter(|&k| k > 0)
        .map_or(stem, |k| &stem[..k]);
    let word = stem.rsplit('_').next().unwrap_or_default();
    if word.chars().count() < 4 {
        return Err(format!(
            "the configuration word derived from `{ssot_rel}` is `{word}`, too short to distinguish a door from an accident."
        ));
    }

    let mut findings: Vec<String> = Vec::new();
    let (binding, number) = arm_binding(NO_REACH_PATH, &ssot_rel);
    findings.extend(binding);
    findings.extend(arm_closure(&members, &surfaces, &owner));
    let (copy_findings, aside, control_hits) = arm_copy(&keys, &surface_literals, &control);
    findings.extend(copy_findings);
    let symbols = match read(corpus, CAPI)? {
        Some(text) => capi_symbols(&text),
        None => return Err(format!("{CAPI} is missing")),
    };
    let cli_text = read(corpus, CLI)?.ok_or_else(|| format!("{CLI} is missing"))?;
    let Some(flags) = cli_flags(&cli_text) else {
        return Ok(Report::refused(
            "analysis-surface-parity: FAIL -- wz-analyze's USAGE constant was not found. A surface read from nothing is not a surface.",
        ));
    };
    findings.extend(arm_vocab(word, &symbols, &flags));

    let scanned: usize = surface_literals.iter().map(|(_, s)| s.len()).sum();
    let mut report = Report::default();
    report.out(format!("{NAME}: SSOT {ssot_rel}, owned by `{owner}`"));
    report.out(match number {
        Some(number) => format!("  binding: NO_REACH_PATH entry {number} rests on that file"),
        None => "  binding: UNRESOLVED -- see findings".to_string(),
    });
    let mut packages: Vec<&str> = surfaces.iter().map(|(_, p)| p.as_str()).collect();
    packages.sort();
    report.out(format!(
        "  closure: {} over {} workspace member(s)",
        packages.join(", "),
        members.len()
    ));
    let mut aside_sorted = aside.clone();
    aside_sorted.sort();
    report.out(format!(
        "  copy: {} honoured key(s), {} usable as evidence, {} set aside as single-segment {}; {scanned} surface file(s) scanned; control found keys in {control_hits} of {} other tracked file(s)",
        keys.len(),
        keys.len() - aside.len(),
        aside.len(),
        py_str_list(&aside_sorted),
        control.len()
    ));
    report.out(format!("  vocab: word `{word}`"));
    if !findings.is_empty() {
        report.err(format!(
            "{NAME}: FAIL -- the analysis surfaces are declared configuration-free and are not."
        ));
        for finding in &findings {
            report.err(format!("  {finding}"));
        }
        report.code = 1;
        return Ok(report);
    }
    report.out(format!("{NAME}: OK"));
    Ok(report)
}

fn selftest_fail(mut report: Report, message: &str) -> Report {
    report.err(format!("{NAME}: SELFTEST FAIL -- {message}"));
    report.code = 1;
    report
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| s.to_string()).collect()
}

/// The script's `--selftest`: every arm driven red by a mutation.
pub fn selftest() -> Report {
    let report = Report::default();
    let mut cases: Vec<(&str, Vec<String>)> = Vec::new();
    let ssot = crate::pylib::config_reader_source::ZENOH_CONFIG_RS;
    let keys = strings(&["mode", "connect/endpoints", "scouting/multicast/enabled"]);

    cases.push((
        "binding, entry gone",
        arm_binding(&[(1, "something else")], ssot).0,
    ));
    let feeds = format!("feeds {ssot}");
    let also = format!("also {ssot}");
    cases.push((
        "binding, two entries",
        arm_binding(&[(2, feeds.as_str()), (5, also.as_str())], ssot).0,
    ));
    let fed = format!("fed by {ssot} which");
    let (ok_binding, number) = arm_binding(&[(2, fed.as_str())], ssot);
    if !ok_binding.is_empty() || number != Some(2) {
        return selftest_fail(
            report,
            "binding: the healthy tree's own shape did not resolve",
        );
    }

    let metadata = serde_json::json!({
        "packages": [
            {"name": "wz-owner", "manifest_path": "/w/wz-runtime-tokio/Cargo.toml"},
            {"name": "wz-mid", "manifest_path": "/w/wz-mid/Cargo.toml",
             "dependencies": [{"name": "wz-owner", "kind": null}]},
            {"name": "wz-surface", "manifest_path": "/w/wz-surface/Cargo.toml",
             "dependencies": [{"name": "wz-mid", "kind": null}]},
            {"name": "wz-clean", "manifest_path": "/w/wz-clean/Cargo.toml", "dependencies": []},
            {"name": "wz-devonly", "manifest_path": "/w/wz-devonly/Cargo.toml",
             "dependencies": [{"name": "wz-owner", "kind": "dev"}]},
            {"name": "wz-target", "manifest_path": "/w/wz-target/Cargo.toml",
             "dependencies": [{"name": "wz-owner", "kind": null, "target": "cfg(unix)"}]},
            {"name": "wz-viadev", "manifest_path": "/w/wz-viadev/Cargo.toml",
             "dependencies": [{"name": "wz-devonly", "kind": null}]},
        ]
    });
    let mans = parse_metadata(&metadata);
    let edge = |dep: &str, kind: &str| vec![(dep.to_string(), kind.to_string())];
    if member(&mans, "wz-target") != Some(&("wz-target".to_string(), edge("wz-owner", "normal"))) {
        return selftest_fail(
            report,
            "metadata: a `cfg`-targeted dependency was not read as normal",
        );
    }
    if member(&mans, "wz-devonly") != Some(&("wz-devonly".to_string(), edge("wz-owner", "dev"))) {
        return selftest_fail(report, "metadata: a dev dependency lost its kind");
    }
    let surface = |package: &str| vec![("s".to_string(), package.to_string())];
    cases.push((
        "closure, transitive",
        arm_closure(&mans, &surface("wz-surface"), "wz-owner"),
    ));
    cases.push((
        "closure, dev edge of the root",
        arm_closure(&mans, &surface("wz-devonly"), "wz-owner"),
    ));
    cases.push((
        "closure, behind a cfg",
        arm_closure(&mans, &surface("wz-target"), "wz-owner"),
    ));
    cases.push((
        "closure, absent package",
        arm_closure(&mans, &surface("wz-ghost"), "wz-owner"),
    ));
    if !arm_closure(&mans, &surface("wz-clean"), "wz-owner").is_empty() {
        return selftest_fail(
            report,
            "closure: a package with no edges was reported as reaching",
        );
    }
    if !arm_closure(&mans, &surface("wz-viadev"), "wz-owner").is_empty() {
        return selftest_fail(report, "closure: a dev edge one hop down was propagated");
    }

    let lits = string_literals;
    let control = vec![lits("let k = \"connect/endpoints\";")];
    let one = |path: &str, literals: Vec<String>| -> SurfaceLiterals {
        vec![("s".to_string(), vec![(path.to_string(), literals)])]
    };
    cases.push((
        "copy, a key spelled in a surface",
        arm_copy(
            &keys,
            &one(
                "surface.rs",
                lits("const K = \"scouting/multicast/enabled\";"),
            ),
            &control,
        )
        .0,
    ));
    cases.push((
        "copy, a key inside a pasted document",
        arm_copy(
            &keys,
            &one("surface.rs", lits("r#\"{ connect/endpoints: [] }\"#")),
            &control,
        )
        .0,
    ));
    cases.push((
        "copy, dead scanner",
        arm_copy(&keys, &one("surface.rs", vec![]), &[lits("nothing")]).0,
    ));
    let no_sources: SurfaceLiterals = vec![("s".to_string(), vec![])];
    cases.push((
        "copy, no usable key",
        arm_copy(&strings(&["mode", "id"]), &no_sources, &control).0,
    ));
    let (clean, aside, hits) = arm_copy(&keys, &one("surface.rs", vec![]), &control);
    if !clean.is_empty() {
        return selftest_fail(report, "copy: a clean surface was reported as copying");
    }
    if aside != ["mode"] || hits != 1 {
        let message = format!(
            "copy: accounting wrong -- set aside {}, control {hits}",
            py_str_list(&aside)
        );
        return selftest_fail(report, &message);
    }
    if !arm_copy(
        &keys,
        &one("c.rs", lits("// see \"connect/endpoints\"")),
        &control,
    )
    .0
    .is_empty()
    {
        return selftest_fail(report, "copy: a key named in a comment was read as a copy");
    }
    if arm_copy(
        &keys,
        &one(
            "u.rs",
            lits("let e = \"tcp://h\"; let k = \"connect/endpoints\";"),
        ),
        &control,
    )
    .0
    .is_empty()
    {
        return selftest_fail(
            report,
            "copy: a key after a `//`-bearing literal went unseen",
        );
    }

    cases.push((
        "vocab, a config door",
        arm_vocab(
            "config",
            &set(&["wz_dissect_config_surface", "wz_dissect_record"]),
            &set(&["--json"]),
        ),
    ));
    cases.push((
        "vocab, a config flag",
        arm_vocab("config", &set(&["wz_dissect_record"]), &set(&["--config"])),
    ));
    cases.push((
        "vocab, no doors read",
        arm_vocab("config", &set(&[]), &set(&["--json"])),
    ));
    cases.push((
        "vocab, no flags read",
        arm_vocab("config", &set(&["wz_dissect_record"]), &set(&[])),
    ));
    if !arm_vocab("config", &set(&["wz_dissect_record"]), &set(&["--json"])).is_empty() {
        return selftest_fail(
            report,
            "vocab: a clean surface was reported as naming configuration",
        );
    }

    let mut report = report;
    for (name, findings) in &cases {
        if findings.is_empty() {
            let message = format!("{name}: the mutation produced NO finding");
            return selftest_fail(report, &message);
        }
        report.out(format!("  selftest red as required: {name}"));
    }
    let two = vec![
        ("a.rs".to_string(), format!("pub const {KEYS_CONST}: x")),
        ("b.rs".to_string(), format!("pub const {KEYS_CONST}: y")),
    ];
    let zero = vec![("a.rs".to_string(), "nothing".to_string())];
    for (label, sources) in [("two definitions", two), ("zero definitions", zero)] {
        if config_ssot(&sources).is_err() {
            report.out(format!("  selftest red as required: ssot, {label}"));
        } else {
            let message = format!("ssot: {label} was accepted");
            return selftest_fail(report, &message);
        }
    }
    report.out(format!(
        "{NAME}: selftest OK ({} mutations red)",
        cases.len() + 2
    ));
    report
}

/// The gate.
pub struct AnalysisSurfaceConfigFree;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &AnalysisSurfaceConfigFree;

impl Gate for AnalysisSurfaceConfigFree {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify analysis_surface_config_free")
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

    fn cli(&self) -> Cli {
        CLI_TABLE
    }

    fn check(&self, cx: &Context) -> Report {
        let result = cx.corpus().map_err(|e| e.to_string()).and_then(run);
        match result {
            Ok(report) => report,
            Err(message) => Report::refused(format!("{NAME}: FAIL -- {message}")),
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match CLI_TABLE.parse(prog(self), argv) {
            Err(stop) => stop.into(),
            Ok(args) if args.flag("selftest") => selftest(),
            Ok(_) => self.check(cx),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "analysis_surface_config_free");
    }

    #[test]
    fn analysis_surface_config_free_selftest_reds_every_mutation() {
        let report = selftest();
        assert_eq!(report.code, 0, "{}", report.stderr);
        assert_eq!(
            report.stdout.matches("selftest red as required").count(),
            16
        );
        assert!(report
            .stdout
            .ends_with("analysis-surface-config-free: selftest OK (16 mutations red)\n"));
    }

    #[test]
    fn analysis_surface_config_free_scans_literals_past_comments_and_raw_fences() {
        let text = "// \"no\"\n/* \"no\" /* \"nested\" */ */ let a = \"x\\\"y\"; let b = r##\"r\"#q\"##; br\"z\"";
        assert_eq!(string_literals(text), ["xy", "r\"#q", "z"]);
        assert_eq!(string_literals("r#\"open"), Vec::<String>::new());
    }

    #[test]
    fn analysis_surface_config_free_reads_the_honoured_keys_without_comments() {
        let text = "pub const HONOURED_CONFIG_KEYS: &[&str] = &[\n    \"mode\", // \"not/this\"\n    \"connect/endpoints\",\n];\n";
        assert_eq!(
            honoured_keys(text),
            Ok(strings(&["mode", "connect/endpoints"]))
        );
        assert!(honoured_keys("pub const HONOURED_CONFIG_KEYS: u8 = 1;").is_err());
    }

    #[test]
    fn analysis_surface_config_free_lists_rust_sources_as_git_ls_files_does() {
        assert!(crate_rust_source("crates/wz-a/src/lib.rs"));
        assert!(!crate_rust_source("crates/build.rs"));
        assert!(!crate_rust_source("tools/x/src/lib.rs"));
    }

    #[test]
    fn analysis_surface_config_free_names_two_bindings_as_python_lists_them() {
        let (findings, number) = arm_binding(&[(5, "a f.rs"), (2, "b f.rs")], "f.rs");
        assert_eq!(number, None);
        assert!(findings[0].starts_with("BINDING: 2 NO_REACH_PATH entries name `f.rs` ([2, 5])."));
    }
}
