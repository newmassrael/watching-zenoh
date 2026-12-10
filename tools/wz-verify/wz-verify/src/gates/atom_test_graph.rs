// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `atom_test_graph`: the derived join of an atom's own code and the tests that name it (Layer A3).
//!
//! The derivation the ports that grade an atom's tests read ([`graph`]). It is the port of the
//! script of the same name, whose output it gave byte for byte, and the rule is this file's; the
//! script stays, with its self-check, for the modules that import it until they are ported:
//! `scripts/audit-catalog-status.sh` (Layer A3), which runs its self-check and its derivation,
//! `lib/depth_axis_census.py` and `lib/token_plane_parity_gate.py`.
//!
//! # The rule
//!
//! An atom's code is joined to the tests that name it in three arms: ARM 1, the symbols a feature's
//! cfg sites gate, a feature owning a site only when it is NECESSARY to it; ARM 2, the identifiers
//! an executing test region names; ARM 3, the public API of an in-tree crate only that feature
//! pulls. Run, the gate is its self-check and nothing else.
//!
//! # Differences from the script
//!
//! 1. The population is the corpus's `.rs` files under `crates/` (tracked, a staged addition
//!    included), where the script walks the disk (`os.walk`); both leave out every directory named
//!    `target`. An untracked source is read there and not here. A directory "is" one when the corpus
//!    holds a file under it.
//! 2. A file that is not UTF-8 is read with its invalid sequences replaced, where the script's
//!    `open(..., encoding="utf-8")` raises and the run ends in a traceback.
//! 3. A self-check failure prints the got and want values in Rust's debug form; the script prints
//!    Python's `repr`, whose order for a set follows the process's hash seed, so a failing run is
//!    never byte-equal in either. A passing self-check prints the same line.
//! 4. A dependency's path is made relative to the root the gate was given (or that root's canonical
//!    form), where the script makes it relative to the parent of `crates` in its working directory;
//!    the two agree when the script runs at the root, as every caller runs it. A `cargo metadata`
//!    that fails is a refusal naming cargo's exit and stderr, where the script dies with
//!    `CalledProcessError`.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, LazyLock};

use serde_json::{Map, Value};
use wz_corpus::py;
use wz_corpus::pyre::{Re, NONE};
use wz_corpus::trace::LOCATION;
use wz_corpus::{CargoMetadata, Corpus, SourceFile, Tracer};

use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::gates::rust_comments::strip_comments;
use crate::pylib::inventory_kinds;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: true,
    paths: &[""],
    env: &[],
    outside: &["the location of the tree"],
};

/// feature -> the symbols (or crate directories) credited to it.
pub type Owned = BTreeMap<String, BTreeSet<String>>;

/// atom -> (owned symbols, the owned symbols a test names).
pub type Graph = HashMap<String, (BTreeSet<String>, BTreeSet<String>)>;

/// atom -> (owned, reached, the arm the reach rests on).
pub type ArmGraph = HashMap<String, (BTreeSet<String>, BTreeSet<String>, Option<&'static str>)>;

fn re(pattern: &str) -> Re {
    Re::new(pattern, NONE)
}

static CFG_START: LazyLock<Re> = LazyLock::new(|| re(r"#\[cfg(?:_attr)?\("));
static FEAT: LazyLock<Re> = LazyLock::new(|| re(r#"feature\s*=\s*"([A-Za-z0-9_-]+)""#));

/// `const` as an fn modifier (only when an `fn` follows it), then the other modifiers.
const MODS: &str = concat!(
    r#"(?:const\s+(?=(?:async\s+|unsafe\s+|extern\s+\"[^\"]*\"\s+)*fn\b))?"#,
    r#"(?:async\s+|unsafe\s+|extern\s+\"[^\"]*\"\s+)*"#
);

static ITEM: LazyLock<Re> = LazyLock::new(|| {
    re(&format!(
        r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:default\s+)?{MODS}(mod|fn|struct|enum|trait|const|static|type)\s+([A-Za-z_][A-Za-z0-9_]*)"
    ))
});
static FN_BACK: LazyLock<Re> = LazyLock::new(|| {
    re(&format!(
        r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:default\s+)?{MODS}fn\s+([A-Za-z_][A-Za-z0-9_]*)"
    ))
});
static TYPE_BACK: LazyLock<Re> = LazyLock::new(|| {
    re(r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:enum|struct|union)\s+[A-Za-z_][A-Za-z0-9_]*")
});
static DECL_NAME: LazyLock<Re> =
    LazyLock::new(|| re(r"^\s*(?:pub(?:\([^)]*\))?\s+)?([A-Za-z_][A-Za-z0-9_]*)"));
static IMPL_HEAD: LazyLock<Re> = LazyLock::new(|| re(r"^\s*(?:unsafe\s+)?impl\b"));
static GENERICS: LazyLock<Re> = LazyLock::new(|| re(r"<[^<>]*(?:<[^<>]*>[^<>]*)*>"));
static TY_NAME: LazyLock<Re> = LazyLock::new(|| re(r"[A-Za-z_][A-Za-z0-9_]*"));
static TEST_MOD: LazyLock<Re> = LazyLock::new(|| re(r"#\[cfg\((?:all\()?\s*test\b"));
static MOD_DECL: LazyLock<Re> =
    LazyLock::new(|| re(r"^\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+([A-Za-z_][A-Za-z0-9_]*)"));
static TEST_ATTR: LazyLock<Re> = LazyLock::new(|| re(r"#\[(?:tokio::)?test\b|#\[rstest\b"));
static IGNORE_ATTR: LazyLock<Re> = LazyLock::new(|| re(r"#\[ignore\b"));
static IDENT: LazyLock<Re> = LazyLock::new(|| re(r"[A-Za-z_][A-Za-z0-9_]*"));
static PUB_ITEM: LazyLock<Re> = LazyLock::new(|| {
    re(&format!(
        r"^\s*pub(?:\([^)]*\))?\s+(?:default\s+)?{MODS}(fn|struct|enum|union|trait|const|static|type)\s+([A-Za-z_][A-Za-z0-9_]*)"
    ))
});
static SCOPE_HEAD: LazyLock<Re> = LazyLock::new(|| {
    re(
        r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:default\s+)?(?:unsafe\s+|async\s+|const\s+)*(impl|mod|trait|fn|struct|enum|union)\b",
    )
});
static IMPL_START: LazyLock<Re> = LazyLock::new(|| re(r"(?:unsafe\s+)?impl\b\s*"));
static IMPL_TOKEN: LazyLock<Re> =
    LazyLock::new(|| re(r"'?[A-Za-z_][A-Za-z0-9_]*(?:\s*::\s*[A-Za-z_][A-Za-z0-9_]*)*"));

/// A keyword is never a symbol.
const KEYWORDS: [&str; 34] = [
    "impl", "where", "for", "in", "if", "else", "match", "let", "fn", "mod", "use", "pub",
    "struct", "enum", "union", "trait", "const", "static", "type", "unsafe", "async", "move",
    "ref", "return", "loop", "while", "dyn", "crate", "super", "self", "Self", "as", "break",
    "continue",
];

/// Symbols too generic to carry evidence: a test naming `new` proves nothing.
const NOISE: [&str; 25] = [
    "new", "default", "drop", "clone", "fmt", "from", "into", "next", "len", "is_empty", "get",
    "set", "run", "build", "encode", "decode", "main", "tests", "test", "id", "value", "inner",
    "kind", "body", "header",
];

/// The words of an `impl` header that lead a type position without being the type.
const NON_TYPE_LEAD: [&str; 6] = ["dyn", "mut", "const", "impl", "unsafe", "for"];

/// The arm that credited an atom's reach, in [`credit_arm`]'s words.
pub const ARM_CFG: &str = "cfg";
pub const ARM_DEP: &str = "crate-api";

fn is_noise(symbol: &str) -> bool {
    NOISE.contains(&symbol)
}

/// The text inside the outermost parens of a `#[cfg(..)]`.
fn cfg_body(blob: &str) -> &str {
    let Some(open) = blob.find('(') else {
        return "";
    };
    let mut depth = 0i64;
    for (j, ch) in blob[open..].char_indices() {
        if ch == '(' {
            depth += 1;
        } else if ch == ')' {
            depth -= 1;
            if depth == 0 {
                return &blob[open + 1..open + j];
            }
        }
    }
    &blob[open + 1..]
}

/// Split on the commas no paren holds.
fn split_top(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0i64;
    let mut cur = String::new();
    for ch in s.chars() {
        if ch == '(' {
            depth += 1;
        } else if ch == ')' {
            depth -= 1;
        }
        if ch == ',' && depth == 0 {
            out.push(std::mem::take(&mut cur));
        } else {
            cur.push(ch);
        }
    }
    if !py::strip(&cur).is_empty() {
        out.push(cur);
    }
    out
}

/// The operator and arguments of an `all(..)` / `any(..)` / `not(..)` node.
fn op_of(e: &str) -> Option<(&'static str, Vec<String>)> {
    for op in ["all", "any", "not"] {
        if let Some(rest) = e.strip_prefix(op) {
            if py::lstrip(rest).starts_with('(') {
                let args = split_top(cfg_body(e))
                    .into_iter()
                    .filter(|a| !py::strip(a).is_empty())
                    .collect();
                return Some((op, args));
            }
        }
    }
    None
}

/// Whether `expr` can be `want` with the feature `off` forced false and every other one free.
fn sat(expr: &str, off: &str, want: bool) -> bool {
    let e = py::strip(expr);
    match op_of(e) {
        Some(("not", args)) => args.first().map_or(want, |a| sat(a, off, !want)),
        Some(("all", args)) => {
            if want {
                args.iter().all(|a| sat(a, off, true))
            } else {
                args.iter().any(|a| sat(a, off, false))
            }
        }
        Some((_, args)) => {
            if want {
                args.iter().any(|a| sat(a, off, true))
            } else {
                args.iter().all(|a| sat(a, off, false))
            }
        }
        None => match FEAT.search(e) {
            Some(m) => !want || m.g(1) != off,
            None => want,
        },
    }
}

/// The features without which the cfg can never be true.
fn necessary_features(blob: &str) -> BTreeSet<String> {
    let body = cfg_body(blob);
    if body.is_empty() {
        return BTreeSet::new();
    }
    FEAT.findall(body)
        .into_iter()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter(|f| !sat(body, f, true))
        .collect()
}

fn count(line: &str, c: char) -> i64 {
    line.matches(c).count() as i64
}

/// The line where the attribute opened at `i` closes (parens balanced, within 24 lines).
fn attr_end(lines: &[&str], i: usize) -> usize {
    let mut depth = 0i64;
    for (j, line) in lines.iter().enumerate().take(i + 24).skip(i) {
        depth += count(line, '(') - count(line, ')');
        if depth <= 0 {
            return j;
        }
    }
    i
}

/// The item line the attribute at `lines[i]` applies to, past further attributes, comments and
/// blanks.
fn item_line(lines: &[&str], i: usize) -> usize {
    let mut j = attr_end(lines, i) + 1;
    while j < lines.len() {
        let s = py::strip(lines[j]);
        if s.is_empty() || s.starts_with("//") {
            j += 1;
            continue;
        }
        if s.starts_with("#[") {
            j = attr_end(lines, j) + 1;
            continue;
        }
        break;
    }
    j
}

/// The self type of a one-line `impl` header.
fn impl_self_type(line: &str) -> Option<String> {
    let m = IMPL_HEAD.match_(line)?;
    let rest = GENERICS.sub_str(&line[m.end()..], " ");
    let rest = match rest.split_once(" for ") {
        Some((_, after)) => after.to_string(),
        None => rest,
    };
    TY_NAME.search(&rest).map(|m| m.whole().to_string())
}

/// The symbol the cfg attribute at `lines[i]` gates.
fn gated_symbol(lines: &[&str], i: usize) -> Option<String> {
    let j = item_line(lines, i);
    if j >= lines.len() {
        return None;
    }
    if let Some(m) = ITEM.match_(lines[j]) {
        return Some(m.g(2).to_string());
    }
    if py::lstrip(lines[j]).starts_with("use ") {
        return None;
    }
    if IMPL_HEAD.match_(lines[j]).is_some() {
        return impl_self_type(lines[j]);
    }
    for k in (i.saturating_sub(399)..=i).rev() {
        if let Some(m) = FN_BACK.match_(lines[k]) {
            return Some(m.g(1).to_string());
        }
        if TYPE_BACK.match_(lines[k]).is_some() {
            return match DECL_NAME.match_(lines[j]) {
                Some(d) if !KEYWORDS.contains(&d.g(1)) => Some(d.g(1).to_string()),
                _ => None,
            };
        }
    }
    None
}

/// feature -> its symbols, for the lines of one file (ARM 1).
pub fn scan_lines(lines: &[&str]) -> Owned {
    let mut owned = Owned::new();
    for (i, line) in lines.iter().enumerate() {
        if CFG_START.search(line).is_none() {
            continue;
        }
        let blob = lines[i..=attr_end(lines, i)].join("\n");
        let features = necessary_features(&blob);
        if features.is_empty() {
            continue;
        }
        let Some(symbol) = gated_symbol(lines, i) else {
            continue;
        };
        if symbol.is_empty() || is_noise(&symbol) {
            continue;
        }
        for feature in features {
            owned.entry(feature).or_default().insert(symbol.clone());
        }
    }
    owned
}

/// The text of a source as Python's text-mode `read()` gives it.
fn source_text(file: &SourceFile) -> Result<String, String> {
    file.text()
        .map(py::universal_newlines)
        .map_err(|e| e.to_string())
}

/// The `.rs` files under `dir`, no directory named `target` below it.
fn rs_files<'c>(corpus: &'c Corpus, dir: &str) -> Vec<&'c SourceFile> {
    let prefix = format!("{}/", dir.trim_end_matches('/'));
    corpus
        .files()
        .iter()
        .filter(|file| {
            let Some(rest) = file.path().strip_prefix(&prefix) else {
                return false;
            };
            let parts: Vec<&str> = rest.split('/').collect();
            file.path().ends_with(".rs") && !parts[..parts.len() - 1].contains(&"target")
        })
        .collect()
}

/// Whether the corpus holds a file under `dir`.
fn is_dir(corpus: &Corpus, dir: &str) -> bool {
    let prefix = format!("{}/", dir.trim_end_matches('/'));
    corpus
        .entries()
        .keys()
        .any(|path| path.starts_with(&prefix))
}

/// `os.path.relpath(path, root)` of a path under the root; none for one outside it.
fn relative_to(tracer: &Tracer, root: &Path, path: &str) -> Option<String> {
    let path = Path::new(path);
    let canonical = tracer.outside(LOCATION).canonicalize(root).ok();
    let roots = std::iter::once(root).chain(canonical.as_deref());
    for base in roots {
        if let Ok(rest) = path.strip_prefix(base) {
            let rest = rest.to_str()?;
            return Some(py::normpath(rest));
        }
    }
    None
}

/// One package's feature table -> {feature: the dependencies it is credited with pulling}.
pub fn attribute_pulls(features: &Map<String, Value>) -> Owned {
    let implies = |feat: &str| -> HashSet<String> {
        let mut seen = HashSet::new();
        let mut stack = vec![feat.to_string()];
        while let Some(top) = stack.pop() {
            let Some(Value::Array(values)) = features.get(&top) else {
                continue;
            };
            for value in values {
                if let Value::String(v) = value {
                    if features.contains_key(v) && !seen.contains(v) {
                        seen.insert(v.clone());
                        stack.push(v.clone());
                    }
                }
            }
        }
        seen
    };
    let names_dep = |feat: &str, dep: &str| -> bool {
        let prefix = format!("{dep}/");
        matches!(features.get(feat), Some(Value::Array(values))
            if values.iter().any(|v| v.as_str().is_some_and(|v| v.starts_with(&prefix))))
    };
    let mut pulls = Owned::new();
    for (feat, values) in features {
        let Value::Array(values) = values else {
            continue;
        };
        for value in values {
            let Some(dep) = value.as_str().and_then(|v| v.strip_prefix("dep:")) else {
                continue;
            };
            let outers: Vec<&String> = features
                .keys()
                .filter(|f| *f != feat && implies(f).contains(feat) && names_dep(f, dep))
                .collect();
            if outers.is_empty() {
                pulls
                    .entry(feat.clone())
                    .or_default()
                    .insert(dep.to_string());
            }
            for owner in outers {
                pulls
                    .entry(owner.clone())
                    .or_default()
                    .insert(dep.to_string());
            }
        }
    }
    pulls
}

/// `cargo metadata --no-deps` in `crates`, the one read of the manifests here (the corpus runs it
/// once for every caller).
fn cargo_metadata(cx: &Context) -> Result<Arc<CargoMetadata>, String> {
    let corpus = cx.corpus().map_err(|e| e.to_string())?;
    let run = corpus
        .cargo_metadata("crates", &["--no-deps", "--format-version", "1"])
        .map_err(|e| e.to_string())?;
    if run.code != Some(0) {
        return Err(format!(
            "cargo metadata --no-deps --format-version 1 exited {:?}: {}",
            run.code,
            py::strip(&run.stderr)
        ));
    }
    Ok(run)
}

/// The packages of a `cargo metadata` run.
fn packages(run: &CargoMetadata) -> Result<&Vec<Value>, String> {
    run.json()?
        .get("packages")
        .and_then(Value::as_array)
        .ok_or_else(|| "cargo metadata holds no packages".to_string())
}

/// The tracked store whose inventory names the catalog.
pub const STORE: &str = "docs/.atomic/workspace.atomic.json";

/// The catalog's atoms: the inventory entries `inventory_kinds::is_atom` names. Every live
/// question here takes it ([`dep_ownership`], [`graph`]) and there is no form without it: asked
/// with none, every package's own feature is a puller, so a consumer crate's knob over an atom's
/// crate (`wz-tls-rustls`'s `channel` over `wz-runtime-coop`) takes the crate from its atom. A
/// store that names no atom is refused.
pub fn catalog(corpus: &Corpus) -> Result<BTreeSet<String>, String> {
    let data = match corpus.json(STORE) {
        Ok(Some(data)) => data,
        Ok(None) => return Err(format!("the catalog store {STORE} is not in the tree")),
        Err(e) => return Err(format!("the catalog store {STORE} could not be read ({e})")),
    };
    let Some(Value::Object(entries)) = data.get("inventory_entries") else {
        return Err(format!("{STORE} holds no `inventory_entries` mapping"));
    };
    let atoms: BTreeSet<String> = entries
        .keys()
        .filter(|eid| inventory_kinds::is_atom(eid))
        .cloned()
        .collect();
    if atoms.is_empty() {
        return Err(format!(
            "{STORE} names no atom, so there is no catalog to ask with"
        ));
    }
    Ok(atoms)
}

/// (feature -> {dependency it pulls}, dependency name -> its crate directory), from
/// `cargo metadata --no-deps` in `crates`.
pub fn dep_forwards(cx: &Context) -> Result<(Owned, BTreeMap<String, String>), String> {
    let corpus = cx.corpus().map_err(|e| e.to_string())?;
    let run = cargo_metadata(cx)?;
    let mut pulls = Owned::new();
    let mut paths = BTreeMap::new();
    let empty = Vec::new();
    for pkg in packages(&run)? {
        let deps = pkg
            .get("dependencies")
            .and_then(Value::as_array)
            .unwrap_or(&empty);
        for dep in deps {
            let Some(path) = dep
                .get("path")
                .and_then(Value::as_str)
                .filter(|p| !p.is_empty())
            else {
                continue;
            };
            let Some(rel) = relative_to(cx.tracer(), cx.root(), path) else {
                continue;
            };
            if rel.starts_with("crates/") && is_dir(corpus, &rel) {
                if let Some(name) = dep.get("name").and_then(Value::as_str) {
                    paths.insert(name.to_string(), rel);
                }
            }
        }
        if let Some(Value::Object(features)) = pkg.get("features") {
            for (feat, deps) in attribute_pulls(features) {
                pulls.entry(feat).or_default().extend(deps);
            }
        }
    }
    Ok((pulls, paths))
}

/// `header` without its leading attributes, brackets balanced.
fn drop_attrs(header: &str) -> &str {
    let mut s = py::lstrip(header);
    while s.starts_with('#') {
        let Some(i) = s.find('[') else {
            break;
        };
        let mut depth = 0i64;
        let mut closed = None;
        for (j, b) in s.bytes().enumerate().skip(i) {
            if b == b'[' {
                depth += 1;
            } else if b == b']' {
                depth -= 1;
                if depth == 0 {
                    closed = Some(j);
                    break;
                }
            }
        }
        let Some(j) = closed else {
            return "";
        };
        s = py::lstrip(&s[j + 1..]);
    }
    s
}

/// `s` after a leading balanced `<..>`; an `->` inside it closes nothing.
fn skip_angle(s: &str) -> &str {
    if !s.starts_with('<') {
        return s;
    }
    let bytes = s.as_bytes();
    let mut depth = 0i64;
    let mut j = 0;
    while j < bytes.len() {
        if s[j..].starts_with("->") {
            j += 2;
            continue;
        }
        if bytes[j] == b'<' {
            depth += 1;
        } else if bytes[j] == b'>' {
            depth -= 1;
            if depth == 0 {
                return &s[j + 1..];
            }
        }
        j += 1;
    }
    ""
}

/// The self type's name of an `impl` header that may span lines and carry generics, a
/// `where` clause, a path or a reference.
pub fn impl_owner(header: &str) -> Option<String> {
    let h = py::split_ws(drop_attrs(header)).join(" ");
    let m = IMPL_START.match_(&h)?;
    let rest = py::strip(skip_angle(&h[m.end()..]));
    let rest = rest.split_once(" where ").map_or(rest, |(head, _)| head);
    let rest = rest.split_once(" for ").map_or(rest, |(_, tail)| tail);
    for token in IMPL_TOKEN.finditer(rest) {
        let word = token.whole();
        if word.starts_with('\'') || NON_TYPE_LEAD.contains(&word) {
            continue;
        }
        let word = word.replace(' ', "");
        return word.rsplit("::").next().map(str::to_string);
    }
    None
}

/// What a `{` opened.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    Impl,
    Mod,
    Other,
    Expr,
}

/// One open brace: what it opened, the type an `impl` is for, and the paren depth an expression
/// brace interrupted.
type Frame = (Scope, Option<String>, i64);

/// Record the item `header` declares, when it is `pub` API in the scope `stack` puts it in.
fn record(header: &str, stack: &[Frame], symbols: &mut BTreeSet<String>) {
    let Some(m) = PUB_ITEM.match_(drop_attrs(header)) else {
        return;
    };
    let name = m.g(2);
    if is_noise(name) {
        return;
    }
    if stack.len() > 1 && stack[..stack.len() - 1].iter().any(|s| s.0 != Scope::Mod) {
        return;
    }
    match stack.last() {
        Some((Scope::Impl, owner, _)) => {
            if let Some(owner) = owner.as_deref().filter(|o| !o.is_empty()) {
                symbols.insert(format!("{owner}::{name}"));
            }
        }
        Some((Scope::Mod, _, _)) | None => {
            symbols.insert(name.to_string());
        }
        Some(_) => {}
    }
}

/// The symbols one source text declares `pub`, each read in the scope its braces put it in.
pub fn public_symbols(text: &str) -> BTreeSet<String> {
    let src = strip_comments(text, true);
    let mut symbols = BTreeSet::new();
    let mut stack: Vec<Frame> = Vec::new();
    let mut paren = 0i64;
    let mut start = 0;
    for (i, ch) in src.char_indices() {
        match ch {
            '(' | '[' => paren += 1,
            ')' | ']' => paren = (paren - 1).max(0),
            ';' if paren == 0 => {
                record(&src[start..i], &stack, &mut symbols);
                start = i + 1;
            }
            '{' => {
                let header = drop_attrs(&src[start..i]);
                if paren == 0 {
                    record(header, &stack, &mut symbols);
                    let kind = SCOPE_HEAD.match_(header).map(|m| m.g(1).to_string());
                    let (scope, owner) = match kind.as_deref() {
                        Some("impl") => (Scope::Impl, impl_owner(header)),
                        Some("mod") => (Scope::Mod, None),
                        _ => (Scope::Other, None),
                    };
                    stack.push((scope, owner, 0));
                    start = i + 1;
                } else {
                    stack.push((Scope::Expr, None, paren));
                    paren = 0;
                }
            }
            '}' => {
                if let Some(top) = stack.pop() {
                    if top.0 == Scope::Expr {
                        paren = top.2;
                        continue;
                    }
                }
                start = i + 1;
            }
            _ => {}
        }
    }
    symbols
}

/// The names a crate's own source declares `pub`.
fn crate_public_symbols(corpus: &Corpus, crate_dir: &str) -> Result<BTreeSet<String>, String> {
    let files = rs_files(corpus, crate_dir);
    let mut symbols = BTreeSet::new();
    for found in corpus.par_map(&files, |file| source_text(file).map(|t| public_symbols(&t))) {
        symbols.extend(found?);
    }
    Ok(symbols)
}

/// feature -> {crate directory}: the in-tree crates no other atom of `atoms` also pulls. A
/// fixture that means every feature to be an atom hands in its own feature names.
pub fn exclusive_crates(
    pulls: &Owned,
    paths: &BTreeMap<String, String>,
    atoms: &BTreeSet<String>,
) -> Owned {
    let pulls: Vec<(&String, &BTreeSet<String>)> = pulls
        .iter()
        .filter(|(feat, _)| atoms.contains(*feat))
        .collect();
    let mut pullers: HashMap<&String, HashSet<&String>> = HashMap::new();
    for (feat, deps) in &pulls {
        for dep in *deps {
            pullers.entry(dep).or_default().insert(feat);
        }
    }
    let mut out = Owned::new();
    for (feat, deps) in &pulls {
        for dep in *deps {
            if pullers[dep].len() == 1 {
                if let Some(path) = paths.get(dep) {
                    out.entry((*feat).clone()).or_default().insert(path.clone());
                }
            }
        }
    }
    out
}

/// atom -> {symbol}: the API of the in-tree crates only this feature pulls (ARM 3).
pub fn dep_ownership(cx: &Context, atoms: &BTreeSet<String>) -> Result<Owned, String> {
    let corpus = cx.corpus().map_err(|e| e.to_string())?;
    let (pulls, paths) = dep_forwards(cx)?;
    let mut owned = Owned::new();
    for (feat, dirs) in exclusive_crates(&pulls, &paths, atoms) {
        for crate_dir in dirs {
            let symbols = crate_public_symbols(corpus, &crate_dir)?;
            if !symbols.is_empty() {
                owned.entry(feat.clone()).or_default().extend(symbols);
            }
        }
    }
    Ok(owned)
}

/// atom -> {symbol}: ARM 1 alone.
pub fn cfg_ownership(corpus: &Corpus) -> Result<Owned, String> {
    let files = rs_files(corpus, "crates");
    let mut owned = Owned::new();
    for found in corpus.par_map(&files, |file| {
        source_text(file).map(|text| scan_lines(&py::splitlines(&text)))
    }) {
        for (feat, symbols) in found? {
            owned.entry(feat).or_default().extend(symbols);
        }
    }
    Ok(owned)
}

/// Which arm a test's reach rests on: [`ARM_CFG`] when a test names a symbol the atom's own cfg
/// gates, [`ARM_DEP`] when it names only crate API, none when it names nothing.
pub fn credit_arm(
    cfg_owned: &BTreeSet<String>,
    reached: &BTreeSet<String>,
) -> Option<&'static str> {
    if reached.is_empty() {
        None
    } else if reached.intersection(cfg_owned).next().is_some() {
        Some(ARM_CFG)
    } else {
        Some(ARM_DEP)
    }
}

/// Whether the test whose attribute sits at `lines[k]` is `#[ignore]`d.
fn test_is_ignored(lines: &[&str], k: usize) -> bool {
    for direction in [1i64, -1] {
        let mut m = k as i64;
        while 0 <= m && (m as usize) < lines.len() && (m - k as i64).abs() < 8 {
            let s = py::strip(lines[m as usize]);
            if IGNORE_ATTR.search(s).is_some() {
                return true;
            }
            if s.starts_with("#[") || s.starts_with("//") || s.is_empty() {
                m += direction;
                continue;
            }
            break;
        }
    }
    false
}

/// The identifiers a test region names, or none when the region executes nothing.
pub fn region_idents(lines: &[&str]) -> Option<HashSet<String>> {
    let tests: Vec<usize> = (0..lines.len())
        .filter(|&k| TEST_ATTR.search(lines[k]).is_some())
        .collect();
    if !tests.is_empty() && tests.iter().all(|&k| test_is_ignored(lines, k)) {
        return None;
    }
    Some(IDENT.findall(&lines.join("\n")).into_iter().collect())
}

/// (first, last) line of every `#[cfg(test)] mod N { .. }` body.
pub fn test_spans(lines: &[&str]) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if TEST_MOD.search(line).is_none() {
            continue;
        }
        let j = item_line(lines, i);
        if j >= lines.len() || MOD_DECL.match_(lines[j]).is_none() {
            continue;
        }
        if py::rstrip(lines[j]).ends_with(';') {
            continue;
        }
        let mut depth = 0i64;
        let mut opened = false;
        let mut end = None;
        for (k, line) in lines.iter().enumerate().skip(j) {
            depth += count(line, '{') - count(line, '}');
            opened = opened || line.contains('{');
            if opened && depth <= 0 {
                end = Some(k);
                break;
            }
        }
        spans.push((j, end.unwrap_or(lines.len() - 1)));
    }
    spans
}

/// The files of `#[cfg(test)] mod N;` bodies.
fn test_file_mods(corpus: &Corpus, path: &str, lines: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    let base = py::dirname(path);
    for (i, line) in lines.iter().enumerate() {
        if TEST_MOD.search(line).is_none() {
            continue;
        }
        for candidate in lines.iter().take(i + 6).skip(i + 1) {
            let Some(m) = MOD_DECL.match_(candidate) else {
                continue;
            };
            if !py::rstrip(candidate).ends_with(';') {
                break;
            }
            let name = m.g(1);
            for cand in [
                py::join(&base, &format!("{name}.rs")),
                py::join(&py::join(&base, name), "mod.rs"),
            ] {
                if corpus.file(&cand).is_some() {
                    out.push(cand);
                }
            }
            break;
        }
    }
    out
}

/// The identifier sets of every test context of the tree, in the walk's order (ARM 2).
pub fn test_regions(corpus: &Corpus) -> Result<Vec<(String, HashSet<String>)>, String> {
    let files = rs_files(corpus, "crates");
    type Found = (Vec<(String, HashSet<String>)>, Vec<String>);
    let per_file = corpus.par_map(&files, |file| -> Result<Found, String> {
        let text = source_text(file)?;
        let lines = py::splitlines(&text);
        let path = file.path();
        let parts: Vec<&str> = path.split('/').collect();
        let mut regions = Vec::new();
        if parts[..parts.len() - 1].contains(&"tests") {
            if let Some(idents) = region_idents(&lines) {
                regions.push((path.to_string(), idents));
            }
            return Ok((regions, Vec::new()));
        }
        let extra = test_file_mods(corpus, path, &lines);
        for (first, last) in test_spans(&lines) {
            if let Some(idents) = region_idents(&lines[first..=last]) {
                regions.push((path.to_string(), idents));
            }
        }
        Ok((regions, extra))
    });
    let mut regions = Vec::new();
    let mut extra = Vec::new();
    for found in per_file {
        let (found, more) = found?;
        regions.extend(found);
        extra.extend(more);
    }
    for path in extra {
        let Some(file) = corpus.file(&path) else {
            continue;
        };
        let text = source_text(file)?;
        if let Some(idents) = region_idents(&py::splitlines(&text)) {
            regions.push((path, idents));
        }
    }
    Ok(regions)
}

/// The subset of `owned` the regions name: a bare symbol by any region naming it, a
/// `Type::name` only by one region naming both halves.
pub fn reached(owned: &BTreeSet<String>, regions: &[HashSet<String>]) -> BTreeSet<String> {
    let bare: BTreeSet<&String> = owned.iter().filter(|s| !s.contains("::")).collect();
    let mut methods: BTreeMap<&str, BTreeMap<&str, &String>> = BTreeMap::new();
    for full in owned.iter().filter(|s| s.contains("::")) {
        if let Some((owner, name)) = full.split_once("::") {
            methods.entry(owner).or_default().insert(name, full);
        }
    }
    let mut hit = BTreeSet::new();
    for idents in regions {
        hit.extend(
            bare.iter()
                .filter(|s| idents.contains(**s))
                .map(|s| (*s).clone()),
        );
        for (owner, names) in &methods {
            if !idents.contains(*owner) {
                continue;
            }
            for (name, full) in names {
                if idents.contains(*name) {
                    hit.insert((*full).clone());
                }
            }
        }
    }
    hit
}

/// (atom -> (owned, reached, arm), the features ARM 3 owns anything for).
pub fn graph_with_arms(
    cx: &Context,
    atoms: &BTreeSet<String>,
) -> Result<(ArmGraph, BTreeSet<String>), String> {
    let corpus = cx.corpus().map_err(|e| e.to_string())?;
    let cfg = cfg_ownership(corpus)?;
    let dep = dep_ownership(cx, atoms)?;
    let regions: Vec<HashSet<String>> = test_regions(corpus)?
        .into_iter()
        .map(|(_, idents)| idents)
        .collect();
    let empty = BTreeSet::new();
    let mut out = ArmGraph::new();
    for atom in cfg.keys().chain(dep.keys()) {
        if out.contains_key(atom) {
            continue;
        }
        let own_cfg = cfg.get(atom).unwrap_or(&empty);
        let mut owned = own_cfg.clone();
        owned.extend(dep.get(atom).unwrap_or(&empty).iter().cloned());
        let hit = reached(&owned, &regions);
        let arm = credit_arm(own_cfg, &hit);
        out.insert(atom.clone(), (owned, hit, arm));
    }
    Ok((out, dep.into_keys().collect()))
}

/// atom -> (owned symbols, the owned symbols an executing test names).
pub fn graph(cx: &Context, atoms: &BTreeSet<String>) -> Result<Graph, String> {
    let (credited, _) = graph_with_arms(cx, atoms)?;
    Ok(credited
        .into_iter()
        .map(|(atom, (owned, hit, _))| (atom, (owned, hit)))
        .collect())
}

const SELFTEST_OWNERSHIP: &str = r#"impl DialConfig {
    #[cfg(feature = "feat-quic")]
    pub fn with_quic(mut self, quic: QuicDialConfig) -> Self {
        self.quic = Some(quic);
        self
    }
}

pub enum DialedLink {
    Tcp(TcpStream),
    #[cfg(all(feature = "feat-vsock", target_os = "linux"))]
    Vsock(VsockStream),
    #[cfg(feature = "feat-udp")]
    Udp { socket: UdpSocket, peer: SocketAddr },
}

pub fn send_declare_final(&self) -> Result<(), SendError> {
    #[cfg(feature = "feat-final")]
    {
        let _ = self.emit_final();
    }
    Ok(())
}

#[cfg(feature = "feat-udp-drv")]
impl UdpDriver {
    pub fn poll(&mut self) -> Option<LinkEvent> {
        None
    }
}

#[cfg(feature = "feat-ws-drv")]
impl<T: Clone> LinkDriver<T> for WsDriver<T> {
    fn close(&mut self) {}
}

#[cfg(feature = "feat-keepalive")]
pub const fn encode_keep_alive() -> [u8; 1] {
    [0x20]
}

#[cfg(feature = "feat-limits")]
pub const MAX_CHUNKS: usize = 32;
"#;

const SELFTEST_METHOD_NAMES: [&str; 5] =
    ["LIMIT", "bind", "peer_id", "rendezvous", "private_helper"];

const SELFTEST_PUBLIC: &str = r#"pub struct Sock;

impl Sock {
    pub const LIMIT: usize = 1;
    pub fn bind(&self) -> &'static str {
        "{ not a scope"
    }
    fn private_helper(&self) {}
}

impl<T> Wrapper<T>
where
    T: Clone,
{
    pub fn peer_id(&self) {}
}

pub mod net {
    pub fn dial() {}
    pub struct Peer;
    impl Peer {
        pub fn rendezvous(&self) {}
    }
}

pub fn free_fn() {
    pub fn local_item() {}
    let v = match 1 { _ => { 2 } };
}

pub fn after_body() {}
"#;

const SELFTEST_ALL_IGNORED: &str = r#"#[tokio::test]
#[ignore = "needs the vsock_loopback kernel module"]
async fn vsock_round_trip() {
    let _ = vsock_pipeline::dial_vsock(addr).await;
}
"#;

const SELFTEST_ONE_RUNS: &str = r#"#[tokio::test]
#[ignore = "needs a foreign binary"]
async fn interop_round_trip() {
    let _ = quic_pipeline::dial_quic(addr).await;
}

#[tokio::test]
async fn loopback_round_trip() {
    let _ = quic_pipeline::dial_quic(addr).await;
}
"#;

const SELFTEST_SPANS: &str = r#"#[cfg(test)]
mod early_tests {
    #[test]
    fn a_unit_test() {
        assert!(inside_the_test_mod());
    }
}

pub mod vsock_pipeline;

pub fn compiled_plugins(version: &str) -> Vec<AdminPlugin> {
    production_only_symbol(version)
}

#[cfg(all(test, feature = "adminspace-core"))]
mod later_tests {
    #[test]
    fn another_unit_test() {
        assert!(also_inside_a_test_mod());
    }
}

#[cfg(test)]
#[cfg(all(
    feature = "alloc",
    feature = "query-reply",
    not(feature = "pubsub-timestamp"),
))]
mod two_attribute_tests {
    #[test]
    fn a_third_unit_test() {
        assert!(behind_a_multiline_attr());
    }
}
"#;

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| s.to_string()).collect()
}

fn idents(items: &[&str]) -> HashSet<String> {
    items.iter().map(|s| s.to_string()).collect()
}

/// Every feature of `pulls` as an atom, for a fixture whose features all are.
fn feature_names(pulls: &Owned) -> BTreeSet<String> {
    pulls.keys().cloned().collect()
}

fn owned_of(pairs: &[(&str, &[&str])]) -> Owned {
    pairs
        .iter()
        .map(|(feat, deps)| (feat.to_string(), set(deps)))
        .collect()
}

/// The paths the ARM 3 fixtures resolve dependencies to.
fn fixture_paths() -> BTreeMap<String, String> {
    [
        ("wz-runtime-coop", "crates/wz-runtime-coop"),
        ("wz-runtime-tokio", "crates/wz-runtime-tokio"),
        ("wz-runtime-core", "crates/wz-runtime-core"),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect()
}

/// The crate directories ending in `suffix` that `owned` credits, sorted.
fn credited_ending(owned: &Owned, suffix: &str) -> Vec<String> {
    let mut out: Vec<String> = owned
        .values()
        .flatten()
        .filter(|c| c.ends_with(suffix))
        .cloned()
        .collect();
    out.sort();
    out
}

/// Every fixture pair of the self-check: the defects each arm was found with and the twins that
/// must survive their fixes. The failures, in the script's words.
pub fn fixture_failures() -> Vec<String> {
    let mut bad = Vec::new();
    let mut eq = |label: &str, got: String, want: String| {
        if got != want {
            bad.push(format!("{label}\n      got  {got}\n      want {want}"));
        }
    };
    let own = scan_lines(&py::splitlines(SELFTEST_OWNERSHIP));
    let of = |feat: &str| format!("{:?}", own.get(feat));
    let some = |items: &[&str]| format!("{:?}", Some(&set(items)));
    eq(
        "ARM1 variant: vsock must own its variant, not the preceding fn",
        of("feat-vsock"),
        some(&["Vsock"]),
    );
    eq(
        "ARM1 variant: a struct-form variant resolves to the variant name",
        of("feat-udp"),
        some(&["Udp"]),
    );
    eq(
        "ARM1 twin: an item cfg still resolves to the item",
        of("feat-quic"),
        some(&["with_quic"]),
    );
    eq(
        "ARM1 impl: an inherent impl resolves to its self type",
        of("feat-udp-drv"),
        some(&["UdpDriver"]),
    );
    eq(
        "ARM1 impl: `impl<T> Trait<T> for Type<T>` resolves to the Type, not the trait and not the generic parameter",
        of("feat-ws-drv"),
        some(&["WsDriver"]),
    );
    eq(
        "ARM1 const fn: `const fn N` is an fn named N, not a const named `fn`",
        of("feat-keepalive"),
        some(&["encode_keep_alive"]),
    );
    eq(
        "ARM1 twin: a real const item still resolves to the const's name",
        of("feat-limits"),
        some(&["MAX_CHUNKS"]),
    );
    eq(
        "ARM1 twin: a cfg inside a body still resolves to the enclosing fn",
        of("feat-final"),
        some(&["send_declare_final"]),
    );

    let paths = fixture_paths();
    let pulls = owned_of(&[
        (
            "feat-coop",
            &["wz-runtime-coop", "wz-runtime-core", "ext-crate"][..],
        ),
        ("feat-tokio", &["wz-runtime-tokio", "wz-runtime-core"][..]),
    ]);
    let excl = exclusive_crates(&pulls, &paths, &feature_names(&pulls));
    eq(
        "ARM3: a feature owns the in-tree crate only IT pulls",
        format!("{:?}", excl.get("feat-coop")),
        some(&["crates/wz-runtime-coop"]),
    );
    eq(
        "ARM3 shared: a crate two features pull is credited to neither",
        format!("{:?}", credited_ending(&excl, "wz-runtime-core")),
        "[]".to_string(),
    );
    eq(
        "ARM3 external: a dep with no in-tree path is not owned",
        format!(
            "{:?}",
            excl.get("feat-coop") == Some(&set(&["crates/wz-runtime-coop"]))
        ),
        "true".to_string(),
    );
    let consumer = owned_of(&[
        ("feat-tokio", &["wz-runtime-tokio", "wz-runtime-core"][..]),
        ("feat-coop", &["wz-runtime-coop", "wz-runtime-core"][..]),
        ("feat-engine", &["wz-runtime-tokio"][..]),
    ]);
    let catalog = set(&["feat-tokio", "feat-coop"]);
    eq(
        "ARM3 consumer: a feature that is no atom does not end the owner's claim",
        format!(
            "{:?}",
            exclusive_crates(&consumer, &paths, &catalog).get("feat-tokio")
        ),
        some(&["crates/wz-runtime-tokio"]),
    );
    eq(
        "ARM3 consumer twin: a catalog naming the consumer feature shares the crate",
        format!(
            "{:?}",
            exclusive_crates(&consumer, &paths, &feature_names(&consumer))
                .get("feat-tokio")
                .is_some_and(|d| d.contains("crates/wz-runtime-tokio"))
        ),
        "false".to_string(),
    );
    let mut with_engine = catalog.clone();
    with_engine.insert("feat-engine".to_string());
    eq(
        "ARM3 consumer twin: two atoms pulling one crate leave it to neither",
        format!(
            "{:?}",
            credited_ending(
                &exclusive_crates(&consumer, &paths, &with_engine),
                "wz-runtime-tokio"
            )
        ),
        "[]".to_string(),
    );
    let split = serde_json::json!({
        "feat-coop": ["feat-coop-fixed", "wz-runtime-coop/alloc", "wz-runtime-core/alloc"],
        "feat-coop-fixed": ["dep:wz-runtime-coop", "dep:wz-runtime-core"],
        "feat-consumer": ["feat-coop", "dep:wz-link"],
        "feat-tokio": ["dep:wz-runtime-core"],
        "feat-transport": ["feat-coop", "wz-runtime-coop?/transport"],
    });
    let mut split_paths = paths.clone();
    split_paths.insert("wz-link".to_string(), "crates/wz-link".to_string());
    let split_excl = match split.as_object() {
        Some(features) => exclusive_crates(
            &attribute_pulls(features),
            &split_paths,
            &features.keys().cloned().collect(),
        ),
        None => Owned::new(),
    };
    eq(
        "ARM3 split: the outer feature that still names the crate owns it",
        format!("{:?}", split_excl.get("feat-coop")),
        some(&["crates/wz-runtime-coop"]),
    );
    let inner: Vec<&str> = ["feat-coop-fixed", "feat-consumer", "feat-transport"]
        .into_iter()
        .filter(|f| {
            split_excl
                .get(*f)
                .is_some_and(|d| d.contains("crates/wz-runtime-coop"))
        })
        .collect();
    eq(
        "ARM3 split: the inner half and a consumer of the outer own nothing",
        format!("{inner:?}"),
        "[]".to_string(),
    );
    eq(
        "ARM3 split: a crate another feature also pulls stays shared",
        format!("{:?}", credited_ending(&split_excl, "wz-runtime-core")),
        "[]".to_string(),
    );

    let pub_syms = public_symbols(SELFTEST_PUBLIC);
    let qualified: Vec<&String> = pub_syms
        .iter()
        .filter(|s| s.contains("::") || SELFTEST_METHOD_NAMES.contains(&s.as_str()))
        .collect();
    eq(
        "ARM3 methods: a method is owned as Type::name, never by its bare name",
        format!("{qualified:?}"),
        format!(
            "{:?}",
            [
                "Peer::rendezvous",
                "Sock::LIMIT",
                "Sock::bind",
                "Wrapper::peer_id"
            ]
        ),
    );
    eq(
        "ARM3 methods: the receiver of a multi-line, generic `impl .. where` header is the type, not the generic parameter or a bound",
        format!("{:?}", pub_syms.contains("Wrapper::peer_id")),
        "true".to_string(),
    );
    for (header, want) in [
        ("impl<T: Fn(u8) -> u8> Foo<T>", "Foo"),
        ("impl<'a> Tr for &'a Bar", "Bar"),
        ("impl super::util::Baz", "Baz"),
        ("unsafe impl Send for Qux", "Qux"),
        ("impl Tr for dyn Quux where X: for<'a> Y", "Quux"),
    ] {
        eq(
            &format!("ARM3 impl owner: `{header}`"),
            format!("{:?}", impl_owner(header)),
            format!("{:?}", Some(want)),
        );
    }
    eq(
        "ARM3 methods: a `pub mod` is a namespace and owns nothing by its name",
        format!("{:?}", pub_syms.contains("net")),
        "false".to_string(),
    );
    eq(
        "ARM3 methods: a `pub fn` inside a fn body is a local item, not the crate's API",
        format!("{:?}", pub_syms.contains("local_item")),
        "false".to_string(),
    );
    eq(
        "ARM3 methods: a private method is not API",
        format!("{:?}", pub_syms.contains("Sock::private_helper")),
        "false".to_string(),
    );
    let bare: Vec<&String> = pub_syms
        .iter()
        .filter(|s| !s.contains("::") && !SELFTEST_METHOD_NAMES.contains(&s.as_str()))
        .collect();
    eq(
        "ARM3 twin: free items, in a module or at the root, stay bare -- including the one declared AFTER a body holding a brace inside a string and a match",
        format!("{bare:?}"),
        format!("{:?}", ["Peer", "Sock", "after_body", "dial", "free_fn"]),
    );
    let hit = |regions: &[&[&str]]| {
        let regions: Vec<HashSet<String>> = regions.iter().copied().map(idents).collect();
        format!("{:?}", reached(&pub_syms, &regions))
    };
    eq(
        "ARM3 reach: a region naming only the method's bare name reaches nothing",
        hit(&[&["bind", "peer_id", "rendezvous"][..]]),
        "{}".to_string(),
    );
    eq(
        "ARM3 reach: the type and the method in ONE region reach Type::name",
        hit(&[&["Sock", "bind"]]),
        format!("{:?}", set(&["Sock", "Sock::bind"])),
    );
    eq(
        "ARM3 reach: the two halves in two DIFFERENT regions do not join",
        hit(&[&["bind"][..], &["Sock"][..]]),
        format!("{:?}", set(&["Sock"])),
    );
    eq(
        "ARM3 reach twin: a bare free fn is reached by its bare name, as before",
        hit(&[&["dial"]]),
        format!("{:?}", set(&["dial"])),
    );

    let gated = set(&["emit_final"]);
    eq(
        "credit arm: a cfg-gated symbol named is ARM 1",
        format!("{:?}", credit_arm(&gated, &set(&["emit_final", "Sock"]))),
        format!("{:?}", Some(ARM_CFG)),
    );
    eq(
        "credit arm: only crate API named is ARM 3",
        format!("{:?}", credit_arm(&gated, &set(&["Sock", "Sock::bind"]))),
        format!("{:?}", Some(ARM_DEP)),
    );
    eq(
        "credit arm: an atom with no cfg symbol reached through its crate is ARM 3",
        format!("{:?}", credit_arm(&BTreeSet::new(), &set(&["Sock"]))),
        format!("{:?}", Some(ARM_DEP)),
    );
    eq(
        "credit arm: nothing named is no arm",
        format!("{:?}", credit_arm(&gated, &BTreeSet::new())),
        "None".to_string(),
    );

    eq(
        "ARM2 ignored: a region whose every test is #[ignore]d proves nothing",
        format!(
            "{:?}",
            region_idents(&py::splitlines(SELFTEST_ALL_IGNORED)).is_none()
        ),
        "true".to_string(),
    );
    let runs = region_idents(&py::splitlines(SELFTEST_ONE_RUNS));
    eq(
        "ARM2 twin: a region with one executing test still contributes",
        format!(
            "{:?}",
            runs.is_some_and(|got| got.contains("quic_pipeline"))
        ),
        "true".to_string(),
    );

    let span_lines = py::splitlines(SELFTEST_SPANS);
    let spans = test_spans(&span_lines);
    let mut named = HashSet::new();
    for (first, last) in &spans {
        named.extend(region_idents(&span_lines[*first..=*last]).unwrap_or_default());
    }
    eq(
        "ARM2 spans: every test module in the file is found, including one behind two attributes where the second is multi-line",
        format!("{}", spans.len()),
        "3".to_string(),
    );
    eq(
        "ARM2 spans: a test mod behind a multi-line 2nd attribute is harvested",
        format!("{:?}", named.contains("behind_a_multiline_attr")),
        "true".to_string(),
    );
    let production: Vec<&str> = [
        "compiled_plugins",
        "production_only_symbol",
        "vsock_pipeline",
    ]
    .into_iter()
    .filter(|s| named.contains(*s))
    .collect();
    eq(
        "ARM2 spans: a production item after a test mod is NOT test evidence",
        format!("{production:?}"),
        "[]".to_string(),
    );
    eq(
        "ARM2 twin: the first test mod's body is still harvested",
        format!("{:?}", named.contains("inside_the_test_mod")),
        "true".to_string(),
    );
    eq(
        "ARM2 twin: a test mod AFTER production code is still harvested",
        format!("{:?}", named.contains("also_inside_a_test_mod")),
        "true".to_string(),
    );
    bad
}

/// The self-check: the fixtures, and the live tree still crediting the atom ARM 3 was built for
/// by a symbol its own lane names.
pub fn selftest_failures(cx: &Context) -> Result<Vec<String>, String> {
    let mut bad = fixture_failures();
    let corpus = cx.corpus().map_err(|e| e.to_string())?;
    let live = dep_ownership(cx, &catalog(corpus)?)?;
    if !live
        .get("runtime-coop")
        .is_some_and(|symbols| symbols.contains("CoopLocalSet"))
    {
        bad.push(
            "ARM3 twin: the live tree stopped crediting runtime-coop with its own crate's API"
                .to_string(),
        );
    }
    Ok(bad)
}

/// The self-check, as a gate.
pub struct AtomTestGraph;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &AtomTestGraph;

impl Gate for AtomTestGraph {
    fn origin(&self) -> Origin {
        Origin::Script("scripts/lib/atom_test_graph.py")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    /// The script is its self-check and nothing else.
    fn check_args(&self) -> &'static [&'static str] {
        &["--selftest"]
    }

    fn check(&self, cx: &Context) -> Report {
        self.selftest(cx)
    }

    fn selftest(&self, cx: &Context) -> Report {
        let bad = match selftest_failures(cx) {
            Ok(bad) => bad,
            Err(e) => return Report::refused(format!("atom_test_graph: {e}")),
        };
        let mut report = Report::default();
        if bad.is_empty() {
            report.out("atom_test_graph self-check OK");
            return report;
        }
        report.code = 1;
        report.out(format!("atom_test_graph self-check FAIL: {}", bad.len()));
        for failure in bad {
            report.out(format!("    - {failure}"));
        }
        report
    }

    /// `--selftest` anywhere on the line runs the self-check; anything else is the usage, on stderr,
    /// exit 2 (the module has no docstring, so the script prints its fallback line).
    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        if argv.iter().any(|arg| arg == "--selftest") {
            return self.selftest(cx);
        }
        let mut report = Report {
            code: 2,
            ..Report::default()
        };
        report.err("atom_test_graph: --selftest");
        report
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "atom_test_graph");
    }

    #[test]
    fn atom_test_graph_fixtures_hold() {
        assert_eq!(fixture_failures(), Vec::<String>::new());
    }

    #[test]
    fn atom_test_graph_reads_the_catalog_and_refuses_one_with_no_atom() {
        let store = r#"{"inventory_entries": {"atom-a": {}, "preset-b": {}, "debt-c": {}}}"#;
        assert_eq!(
            catalog(&Corpus::in_memory([(STORE, store)])),
            Ok(set(&["atom-a"]))
        );
        let none = r#"{"inventory_entries": {"preset-b": {}, "debt-c": {}}}"#;
        assert!(catalog(&Corpus::in_memory([(STORE, none)])).is_err());
        assert!(catalog(&Corpus::in_memory([("other.json", "{}")])).is_err());
    }

    #[test]
    fn atom_test_graph_credits_the_live_runtime_coop_with_its_crate() {
        let cx = Context::new(crate::gate::this_repository());
        let catalog = catalog(cx.corpus().expect("the tree is read")).expect("the store is read");
        assert!(catalog.contains("runtime-coop"));
        assert!(!catalog.contains("channel"));
        assert_eq!(
            selftest_failures(&cx).expect("the live tree is read"),
            Vec::<String>::new()
        );
    }

    #[test]
    fn atom_test_graph_owns_by_necessity_not_by_mention() {
        let lines = [
            r#"#[cfg(any(feature = "a", feature = "b"))]"#,
            "pub fn shared() {}",
            r#"#[cfg(all(feature = "a", not(feature = "c")))]"#,
            "pub fn only_a() {}",
        ];
        let own = scan_lines(&lines);
        assert_eq!(own.get("a"), Some(&set(&["only_a"])));
        assert_eq!(own.get("b"), None);
        assert_eq!(own.get("c"), None);
    }

    #[test]
    fn atom_test_graph_resolves_variants_impls_and_bodies() {
        let own = scan_lines(&py::splitlines(SELFTEST_OWNERSHIP));
        assert_eq!(own.get("feat-vsock"), Some(&set(&["Vsock"])));
        assert_eq!(own.get("feat-ws-drv"), Some(&set(&["WsDriver"])));
        assert_eq!(
            own.get("feat-keepalive"),
            Some(&set(&["encode_keep_alive"]))
        );
        assert_eq!(own.get("feat-final"), Some(&set(&["send_declare_final"])));
    }

    #[test]
    fn atom_test_graph_reads_public_api_by_scope() {
        let symbols = public_symbols(SELFTEST_PUBLIC);
        assert!(symbols.contains("Sock::bind"));
        assert!(symbols.contains("Wrapper::peer_id"));
        assert!(!symbols.contains("bind"));
        assert!(!symbols.contains("net"));
        assert!(!symbols.contains("local_item"));
        assert!(symbols.contains("after_body"));
    }

    #[test]
    fn atom_test_graph_ignored_regions_prove_nothing() {
        assert!(region_idents(&py::splitlines(SELFTEST_ALL_IGNORED)).is_none());
        assert!(region_idents(&py::splitlines(SELFTEST_ONE_RUNS))
            .is_some_and(|ids| ids.contains("quic_pipeline")));
        assert_eq!(test_spans(&py::splitlines(SELFTEST_SPANS)).len(), 3);
    }

    #[test]
    fn atom_test_graph_usage_without_selftest() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let report = GATE.main(&cx, &[]);
        assert_eq!(
            (report.code, report.stderr.as_str()),
            (2, "atom_test_graph: --selftest\n")
        );
    }
}
