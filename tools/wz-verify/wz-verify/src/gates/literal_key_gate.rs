// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `literal-key`: no shipped path builds a cookie signing key from a literal.
//!
//! The port of `scripts/lib/literal_key_gate.py`, whose docstring states why the property is held
//! per site rather than counted per file, how a site is classed and the blind spots. With no
//! argument (as `run-ci.sh` runs it), with `--root ROOT` and with `--selftest` it prints what the
//! script prints, on the same streams, with the same exit codes.
//!
//! Deliberate differences:
//!
//! 1. The population is the corpus's `.rs` files, not `git ls-files`: a file git does not ignore
//!    and nobody has added yet is read too, and a module a declaration names is looked for among
//!    them, not on the disk. A tree with no such file reads the same.
//! 2. A tree the corpus cannot be read from (a `--root` that is no git work tree) is refused with
//!    `literal-key: <the corpus's error>` on stderr and exit 1, where the script words the failure
//!    of `git ls-files` (or dies on the exception `subprocess` raises).
//! 3. The manifest a package's `publish` is read from is looked for in the tree, not also in the
//!    directories above its root.
//! 4. The masked text blanks a multi-byte character with as many spaces as it has bytes, so an
//!    offset into it is one into the source; the script blanks it with one space and counts in
//!    characters. Both read the same sites on the same lines.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::LazyLock;

use wz_corpus::py;
use wz_corpus::pyre::{self, Re};
use wz_corpus::Corpus;

use crate::gate::{prog, Context, Gate, Report};
use crate::text::{py_str, py_str_list};

/// A construction, found on the masked text so a call quoted in a comment is not one.
static CALL: LazyLock<Re> = LazyLock::new(|| Re::new(r"SigningKey\s*::\s*new\s*\(\s*", pyre::NONE));
/// A literal argument: `vec!`, an array, a byte string (raw or not) or `include_bytes!`.
static LITERAL: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r##"&?\s*(?:vec!\s*\[|\[|\*?b?r?#*"|include_bytes!\s*\()"##,
        pyre::NONE,
    )
});
/// A named argument: a path whose last segment is not a call or a macro.
static NAMED_ARG: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"&?\s*(?:[A-Za-z_]\w*\s*::\s*)*([A-Za-z_]\w*)\b(?!\s*[!(])",
        pyre::NONE,
    )
});
/// A `const` or immutable `static` item, up to its initializer.
static CONST_ITEM: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"\b(?:const|static)\s+(?!mut\b)([A-Za-z_]\w*)\s*:[^=]*=\s*",
        pyre::NONE,
    )
});
static CONST_HINT: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r##"\b(?:const|static)\s+\w+\s*:[^=]*=\s*&?\s*(?:vec!|\[|\*?b?r?#*"|include_bytes!)"##,
        pyre::NONE,
    )
});
/// Files whose literal keys no cfg predicate gates, each with its count, watched both ways.
/// The test-support crate's two fixture builders: deterministic by design, not published.
const EXEMPT: [(&str, usize); 1] = [("crates/wz-runtime-tokio-test-support/src/sessions.rs", 2)];
const HAS_SITE: &str = "SigningKey";
static CFG_TEST_HINT: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"#!?\[\s*cfg\s*\([^\]]*\btest\b", pyre::NONE));
static RAW_OPEN: LazyLock<Re> = LazyLock::new(|| Re::new(r#"b?r(#*)""#, pyre::NONE));
static MOD_DECL: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"\A\s*(?:pub\s*(?:\([^)]*\)\s*)?)?mod\s+([A-Za-z_][A-Za-z0-9_]*)\s*\Z",
        pyre::NONE,
    )
});
static PLAIN_MOD: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^[ \t]*(?:pub\s*(?:\([^)]*\)\s*)?)?mod\s+([A-Za-z_][A-Za-z0-9_]*)\s*;",
        pyre::M,
    )
});
static ATTRIBUTE: LazyLock<Re> = LazyLock::new(|| Re::new(r"#!?\[", pyre::NONE));
static CFG: LazyLock<Re> = LazyLock::new(|| Re::new(r"\Acfg\s*\((.*)\)\Z", pyre::S));
static COMBINATOR: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\A(all|any|not)\s*\((.*)\)\Z", pyre::S));
static TABLE: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\[([^\]]+)\]\s*$", pyre::M));
static PUBLISH: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\s*publish\s*=\s*(\S+)", pyre::M));

// ── masking ─────────────────────────────────────────────────────────────────

/// The first offset of `needle` in `hay` at or after `from`.
fn find(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    hay.get(from..)?
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|at| from + at)
}

/// `text` with comment and literal content blanked, its byte length and lines kept, so an
/// offset into it is one into `text`.
pub fn mask(text: &str) -> String {
    let src = text.as_bytes();
    let n = src.len();
    let mut out = src.to_vec();
    let blank = |out: &mut Vec<u8>, a: usize, b: usize| {
        for byte in out.iter_mut().take(b.min(n)).skip(a) {
            if *byte != b'\n' {
                *byte = b' ';
            }
        }
    };
    let mut i = 0;
    while i < n {
        let c = src[i];
        if c == b'/' && src[i..].starts_with(b"//") {
            let j = find(src, b"\n", i).unwrap_or(n);
            blank(&mut out, i, j);
            i = j;
        } else if c == b'/' && src[i..].starts_with(b"/*") {
            let (mut depth, mut j) = (1, i + 2);
            while j < n && depth > 0 {
                if src[j..].starts_with(b"/*") {
                    depth += 1;
                    j += 2;
                } else if src[j..].starts_with(b"*/") {
                    depth -= 1;
                    j += 2;
                } else {
                    j += 1;
                }
            }
            blank(&mut out, i, j);
            i = j;
        } else if (c == b'b' || c == b'r')
            && !text[..i]
                .chars()
                .next_back()
                .is_some_and(|prev| py::is_alnum(prev) || prev == '_')
        {
            let Some(open) = RAW_OPEN.match_(&text[i..]) else {
                i += 1;
                continue;
            };
            let close = format!("\"{}", open.g(1));
            let j = find(src, close.as_bytes(), i + open.end()).map_or(n, |at| at + close.len());
            blank(&mut out, i, j);
            i = j;
        } else if c == b'"' {
            let mut j = i + 1;
            while j < n {
                if src[j] == b'\\' {
                    j += 2;
                    continue;
                }
                if src[j] == b'"' {
                    j += 1;
                    break;
                }
                j += 1;
            }
            blank(&mut out, i, j);
            i = j;
        } else if c == b'\'' {
            // A lifetime is not a char literal, and treating one as the start of a literal
            // swallows the rest of the file.
            let next = text.get(i + 1..).and_then(|rest| rest.chars().next());
            let after = next.map_or(n, |ch| i + 1 + ch.len_utf8());
            if next == Some('\\') {
                let j = find(src, b"'", i + 2).map_or(i + 2, |at| at + 1);
                blank(&mut out, i, j);
                i = j;
            } else if after < n && src[after] == b'\'' {
                blank(&mut out, i, after + 1);
                i = after + 1;
            } else {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    String::from_utf8(out).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

// ── cfg predicates and items ────────────────────────────────────────────────

/// The comma-separated parts of a cfg predicate, at paren depth zero.
fn split_top(inner: &str) -> Vec<String> {
    let (mut parts, mut depth, mut start) = (Vec::new(), 0i64, 0);
    for (idx, ch) in inner.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(&inner[start..idx]);
                start = idx + 1;
            }
            _ => {}
        }
    }
    parts.push(&inner[start..]);
    parts
        .into_iter()
        .map(py::strip)
        .filter(|part| !part.is_empty())
        .map(str::to_string)
        .collect()
}

/// Whether no build satisfying `pred` can omit `test`: `all` when any arm does, `any` only when
/// every arm does, `not` never.
pub fn requires_test(pred: &str) -> bool {
    let pred = py::strip(pred);
    if pred == "test" {
        return true;
    }
    let Some(m) = COMBINATOR.match_(pred) else {
        return false;
    };
    let (op, parts) = (m.g(1), split_top(m.g(2)));
    if parts.is_empty() {
        return false;
    }
    match op {
        "all" => parts.iter().any(|part| requires_test(part)),
        "any" => parts.iter().all(|part| requires_test(part)),
        _ => false,
    }
}

/// One attribute: its `#`, its closing `]` (or the end), the span inside the brackets and
/// whether it is an inner one.
struct Attribute {
    start: usize,
    end: usize,
    inner: (usize, usize),
    is_inner: bool,
}

fn attributes(masked: &str) -> Vec<Attribute> {
    let bytes = masked.as_bytes();
    ATTRIBUTE
        .finditer(masked)
        .iter()
        .map(|m| {
            let start = m.start();
            let mut j = m.end() - 1;
            let mut depth = 0i64;
            while j < bytes.len() {
                if bytes[j] == b'[' {
                    depth += 1;
                } else if bytes[j] == b']' {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                j += 1;
            }
            Attribute {
                start,
                end: j,
                inner: (m.end(), j),
                is_inner: bytes[start + 1] == b'!',
            }
        })
        .collect()
}

fn cfg_predicate(text: &str, inner: (usize, usize)) -> Option<String> {
    let body = py::strip(text.get(inner.0..inner.1).unwrap_or(""));
    CFG.match_(body).map(|m| m.g(1).to_string())
}

/// The end offset of the item an attribute decorates, and its head text. A brace-less item ends
/// at its semicolon and has no interior.
fn item_span(masked: &str, attr_end: usize) -> (usize, &str) {
    let bytes = masked.as_bytes();
    let n = bytes.len();
    let head = |stop: usize| masked.get(attr_end + 1..stop).unwrap_or("");
    let (mut i, mut depth) = (attr_end + 1, 0i64);
    while i < n {
        match bytes[i] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b'{' if depth == 0 => {
                let (mut j, mut brace) = (i, 0i64);
                while j < n {
                    if bytes[j] == b'{' {
                        brace += 1;
                    } else if bytes[j] == b'}' {
                        brace -= 1;
                        if brace == 0 {
                            break;
                        }
                    }
                    j += 1;
                }
                return (j.min(n - 1), head(i));
            }
            b';' if depth == 0 => return (i, head(i)),
            _ => {}
        }
        i += 1;
    }
    (
        n.saturating_sub(1),
        masked.get(attr_end + 1..).unwrap_or(""),
    )
}

/// Whether a file can hold a cfg attribute naming `test` (`cfg` is a prefilter the hint needs).
fn may_gate_test(text: &str) -> bool {
    text.contains("cfg") && CFG_TEST_HINT.is_match(text)
}

/// The offset spans a file gates behind `test`.
fn test_spans(text: &str) -> Vec<(usize, usize)> {
    if !may_gate_test(text) {
        return Vec::new();
    }
    let masked = mask(text);
    let mut spans = Vec::new();
    for attr in attributes(&masked) {
        match cfg_predicate(text, attr.inner) {
            Some(pred) if requires_test(&pred) => {}
            _ => continue,
        }
        if attr.is_inner {
            return vec![(0, text.len())];
        }
        let (stop, _) = item_span(&masked, attr.end);
        spans.push((attr.start, stop));
    }
    spans
}

/// The module names a file declares test-only, in a file of their own.
fn test_modules(text: &str) -> Vec<String> {
    if !may_gate_test(text) {
        return Vec::new();
    }
    let masked = mask(text);
    let mut names = Vec::new();
    for attr in attributes(&masked) {
        if attr.is_inner {
            continue;
        }
        match cfg_predicate(text, attr.inner) {
            Some(pred) if requires_test(&pred) => {}
            _ => continue,
        }
        let (stop, head) = item_span(&masked, attr.end);
        // Only the brace-less form names another file: an inline module has the same head.
        if masked.as_bytes()[stop] != b';' {
            continue;
        }
        if let Some(m) = MOD_DECL.match_(head) {
            names.push(m.g(1).to_string());
        }
    }
    names
}

// ── the tree ────────────────────────────────────────────────────────────────

/// A file's text as `Path.read_text(errors="replace")` gives it.
fn read(corpus: &Corpus, path: &str) -> Result<String, String> {
    match corpus.text(path) {
        Ok(Some(text)) => Ok(py::universal_newlines(text)),
        Ok(None) => Err(format!("literal-key: {path}: no such file in the tree")),
        Err(e) => Err(format!("literal-key: {e}")),
    }
}

/// The file module `name` declared in `declarer` lives in, when the tree has one.
fn module_file(corpus: &Corpus, declarer: &str, name: &str) -> Option<String> {
    let file = py::basename(declarer);
    let base = if matches!(file, "mod.rs" | "lib.rs" | "main.rs") {
        py::dirname(declarer)
    } else {
        match file.rfind('.') {
            Some(dot) if dot > 0 => declarer[..declarer.len() - (file.len() - dot)].to_string(),
            _ => declarer.to_string(),
        }
    };
    let under = |leaf: String| {
        if base.is_empty() {
            leaf
        } else {
            format!("{base}/{leaf}")
        }
    };
    [under(format!("{name}.rs")), under(format!("{name}/mod.rs"))]
        .into_iter()
        .find(|candidate| corpus.file(candidate).is_some())
}

/// The files reachable only through a test-gated module declaration, transitively.
fn test_only_files(
    corpus: &Corpus,
    texts: &[(String, String)],
) -> Result<BTreeSet<String>, String> {
    let mut frontier = Vec::new();
    for (path, text) in texts {
        for name in test_modules(text) {
            frontier.extend(module_file(corpus, path, &name));
        }
    }
    let mut found = BTreeSet::new();
    while let Some(path) = frontier.pop() {
        if !found.insert(path.clone()) {
            continue;
        }
        let text = read(corpus, &path)?;
        for name in PLAIN_MOD.findall(&mask(&text)) {
            frontier.extend(module_file(corpus, &path, &name));
        }
    }
    Ok(found)
}

fn line_of(text: &str, offset: usize) -> usize {
    text.as_bytes()[..offset.min(text.len())]
        .iter()
        .filter(|byte| **byte == b'\n')
        .count()
        + 1
}

/// The body of `[package]`, or none when the manifest declares no package.
fn package_table(text: &str) -> Option<&str> {
    let bounds: Vec<(String, usize, usize)> = TABLE
        .finditer(text)
        .iter()
        .map(|m| (py::strip(m.g(1)).to_string(), m.start(), m.end()))
        .collect();
    for (idx, (name, _, end)) in bounds.iter().enumerate() {
        if name != "package" {
            continue;
        }
        let stop = bounds.get(idx + 1).map_or(text.len(), |next| next.1);
        return Some(text.get(*end..stop).unwrap_or(""));
    }
    None
}

/// Whether the package owning `rel` may be published, or none if unknown; anything but a literal
/// `false` reads as publishable.
fn package_publishes(corpus: &Corpus, rel: &str) -> Option<bool> {
    let mut dir = py::dirname(rel);
    loop {
        let manifest = if dir.is_empty() {
            "Cargo.toml".to_string()
        } else {
            format!("{dir}/Cargo.toml")
        };
        if corpus.file(&manifest).is_some() {
            let text = match corpus.text(&manifest) {
                Ok(Some(text)) => py::universal_newlines(text),
                _ => return None,
            };
            if let Some(body) = package_table(&text) {
                let publish = PUBLISH.search(body);
                return Some(!publish.is_some_and(|m| m.g(1).trim_end_matches(',') == "false"));
            }
        }
        if dir.is_empty() {
            return None;
        }
        dir = py::dirname(&dir);
    }
}

/// The tracked sources under `crates/` and `deploy/` with a `src` component and no `tests` one.
fn source_files(corpus: &Corpus) -> Vec<String> {
    let mut out: Vec<String> = corpus
        .entries()
        .iter()
        .filter(|(path, entry)| {
            let parts: Vec<&str> = path.split('/').collect();
            entry.is_blob()
                && path.ends_with(".rs")
                && matches!(parts[0], "crates" | "deploy")
                && parts.contains(&"src")
                && !parts.contains(&"tests")
                && corpus.file(path).is_some()
        })
        .map(|(path, _)| path.clone())
        .collect();
    out.sort();
    out
}

/// The package directory a source belongs to (`crates/<name>`, `deploy/<name>`).
fn crate_of(path: &str) -> String {
    path.split('/').take(2).collect::<Vec<_>>().join("/")
}

/// Per package, the `const` and immutable `static` items whose initializer is a literal key.
fn literal_constants(texts: &[(String, String)]) -> BTreeMap<String, BTreeSet<String>> {
    let users: BTreeSet<String> = texts
        .iter()
        .filter(|(_, text)| text.contains(HAS_SITE))
        .map(|(path, _)| crate_of(path))
        .collect();
    let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (path, text) in texts {
        if !users.contains(&crate_of(path))
            || !(text.contains("const") || text.contains("static"))
            || !CONST_HINT.is_match(text)
        {
            continue;
        }
        let masked = mask(text);
        for m in CONST_ITEM.finditer(&masked) {
            if LITERAL.match_(&text[m.end()..]).is_some() {
                out.entry(crate_of(path))
                    .or_default()
                    .insert(m.g(1).to_string());
            }
        }
    }
    out
}

/// The offsets of the constructions whose argument is a literal, or a constant of the package
/// whose initializer is one.
fn literal_sites(text: &str, constants: Option<&BTreeSet<String>>) -> Vec<usize> {
    let mut hits = Vec::new();
    for m in CALL.finditer(&mask(text)) {
        let rest = &text[m.end()..];
        if LITERAL.match_(rest).is_some() {
            hits.push(m.start());
            continue;
        }
        if let Some(named) = NAMED_ARG.match_(rest) {
            if constants.is_some_and(|names| names.contains(named.g(1))) {
                hits.push(m.start());
            }
        }
    }
    hits
}

/// What the population holds.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub total: usize,
    pub gated: usize,
    pub ungated: usize,
    pub files: usize,
}

/// The failures and the counts over `files`.
fn evaluate(
    corpus: &Corpus,
    files: &[String],
    exempt: &BTreeMap<String, usize>,
) -> Result<(Vec<String>, Counts), String> {
    let mut texts = Vec::with_capacity(files.len());
    for path in files {
        texts.push((path.clone(), read(corpus, path)?));
    }
    let only_test = test_only_files(corpus, &texts)?;
    let consts = literal_constants(&texts);
    let mut counts = Counts {
        files: files.len(),
        ..Counts::default()
    };
    let mut ungated: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (path, text) in &texts {
        if !text.contains(HAS_SITE) {
            continue;
        }
        let hits = literal_sites(text, consts.get(&crate_of(path)));
        if hits.is_empty() {
            continue;
        }
        counts.total += hits.len();
        if only_test.contains(path) {
            counts.gated += hits.len();
            continue;
        }
        let spans = test_spans(text);
        for offset in hits {
            if spans.iter().any(|(a, b)| *a <= offset && offset <= *b) {
                counts.gated += 1;
            } else {
                ungated
                    .entry(path.clone())
                    .or_default()
                    .push(line_of(text, offset));
            }
        }
    }
    let mut failures = Vec::new();
    for (rel, lines) in &ungated {
        let found = lines.len();
        let Some(&want) = exempt.get(rel) else {
            let joined: Vec<String> = lines.iter().map(usize::to_string).collect();
            failures.push(format!(
                "{rel} builds a SigningKey from a literal outside any test-gated item \
                 (line(s) {}). A shipped acceptor's cookie key must come from \
                 SigningKey::from_entropy -- a literal here is published with the repo.",
                joined.join(", ")
            ));
            continue;
        };
        if found > want {
            failures.push(format!(
                "{rel} has {found} ungated literal key site(s), allowance {want} -- justify \
                 the new one or gate it"
            ));
        } else if found < want {
            failures.push(format!(
                "{rel} has {found} ungated literal key site(s) but the allowance still says \
                 {want} -- lower it in this commit"
            ));
        } else if package_publishes(corpus, rel) != Some(false) {
            failures.push(format!(
                "{rel} is exempt, and its package does not declare publish = false -- the \
                 exemption rests on the crate not being published, so that has to be true in \
                 the manifest"
            ));
        }
    }
    for rel in exempt.keys() {
        if !ungated.contains_key(rel) {
            failures.push(format!(
                "the allowance names {rel}, which has no ungated literal key site (or no longer \
                 exists) -- drop the row"
            ));
        }
    }
    if counts.total == 0 {
        failures.push(
            "no site matched the needle anywhere in the population. A gate with nothing to \
             grade is not a clean tree, it is a broken scan."
                .to_string(),
        );
    }
    counts.ungated = ungated.values().map(Vec::len).sum();
    Ok((failures, counts))
}

fn exempt_rows() -> BTreeMap<String, usize> {
    EXEMPT
        .iter()
        .map(|(path, count)| (path.to_string(), *count))
        .collect()
}

/// The gate over a tree.
fn run(corpus: &Corpus) -> Report {
    let files = source_files(corpus);
    let (failures, counts) = match evaluate(corpus, &files, &exempt_rows()) {
        Ok(found) => found,
        Err(message) => return Report::refused(message),
    };
    let mut report = Report::default();
    for line in &failures {
        report.out(format!("  literal-key FAIL: {line}"));
    }
    if !failures.is_empty() {
        report.code = 1;
        return report;
    }
    report.out(format!(
        "  literal-key: {} literal key site(s) over {} tracked source(s) -- {} gated behind \
         `test` by structure, {} exempt by a named row; no shipped path builds a cookie signing \
         key from a literal",
        counts.total, counts.files, counts.gated, counts.ungated
    ));
    report
}

// ── the selftest ────────────────────────────────────────────────────────────

const PREDICATE_CASES: [(&str, bool); 9] = [
    ("test", true),
    ("all(test, feature = \"x\")", true),
    ("all(feature = \"x\", all(test, unix))", true),
    ("any(test, test)", true),
    ("any(test, feature = \"x\")", false),
    ("not(test)", false),
    ("feature = \"test\"", false),
    ("target_os = \"linux\"", false),
    ("all()", false),
];

const GATED: &str =
    "#[cfg(test)]\nmod tests {\n    fn k() { SigningKey::new(vec![7u8; 32]); }\n}\n";
const COMPOUND: &str = "#[cfg(all(test, feature = \"x\"))]\nmod tests {\n    fn k() { SigningKey::new(vec![7u8; 32]); }\n}\n";
const ANY_ARM: &str = "#[cfg(any(test, feature = \"x\"))]\nmod m {\n    fn k() { SigningKey::new(vec![7u8; 32]); }\n}\n";
const SHIPPED: &str = "fn k() { SigningKey::new(vec![7u8; 32]); }\n";
const ARRAY: &str = "fn k() { SigningKey::new([0u8; 32].to_vec()); }\n";
const BRACELESS: &str = "#[cfg(test)]\nuse crate::signing_key::SigningKey;\nfn k() { SigningKey::new(vec![7u8; 32]); }\n";
const QUOTED: &str = "/// builds SigningKey::new(vec![7u8; 32]) for the caller\nfn k() {}\n";
const LIFETIME: &str =
    "fn q<'a>(s: &'a str) -> &'a str { s }\nfn k() { SigningKey::new(vec![7u8; 32]); }\n";
const INNER: &str = "#![cfg(test)]\nfn k() { SigningKey::new(vec![7u8; 32]); }\n";
const BYTES: &str = "fn k() { SigningKey::new(b\"0123456789abcdef0123456789abcdef\".to_vec()); }\n";
const INCLUDED: &str = "fn k() { SigningKey::new(include_bytes!(\"key.bin\").to_vec()); }\n";
const CONST_KEY: &str =
    "const KEY: [u8; 32] = [7u8; 32];\nfn k() { SigningKey::new(KEY.to_vec()); }\n";
const STATIC_KEY: &str = "pub static COOKIE_KEY: &[u8] = b\"0123456789abcdef0123456789abcdef\";\nfn k() { SigningKey::new(crate::COOKIE_KEY.to_vec()); }\n";
const GATED_CONST: &str = "const KEY: [u8; 32] = [7u8; 32];\n#[cfg(test)]\nmod tests {\n    fn k() { SigningKey::new(super::KEY.to_vec()); }\n}\n";
const PARAM_KEY: &str = "fn k(key: &[u8]) { SigningKey::new(key.to_vec()); }\n";
const ENTROPY_STATIC: &str =
    "static mut KEY: [u8; 32] = [0u8; 32];\nfn k() { SigningKey::new(KEY.to_vec()); }\n";
const TAKEN: &str = "fn k(buf: &mut Vec<u8>) { SigningKey::new(std::mem::take(buf)); }\n";

/// A source, and the sites it should leave gated and ungated.
const FILE_CASES: [(&str, &str, usize, usize); 17] = [
    ("a cfg(test) module is gated", GATED, 1, 0),
    ("all(test, feature) is gated", COMPOUND, 1, 0),
    ("any(test, feature) is NOT gated", ANY_ARM, 0, 1),
    ("a plain fn is not gated", SHIPPED, 0, 1),
    ("an array argument is a literal too", ARRAY, 0, 1),
    (
        "a brace-less cfg(test) item gates nothing after it",
        BRACELESS,
        0,
        1,
    ),
    ("a needle in a doc comment is not a site", QUOTED, 0, 0),
    ("a lifetime does not open a literal", LIFETIME, 0, 1),
    ("an inner cfg(test) gates the whole file", INNER, 1, 0),
    ("a byte string argument is a literal", BYTES, 0, 1),
    ("a checked-in file is a literal", INCLUDED, 0, 1),
    (
        "a const with a literal initializer is a literal",
        CONST_KEY,
        0,
        1,
    ),
    (
        "a static byte string reached by path is a literal",
        STATIC_KEY,
        0,
        1,
    ),
    (
        "a literal const used only under cfg(test) is gated",
        GATED_CONST,
        1,
        0,
    ),
    ("a parameter is not a literal", PARAM_KEY, 0, 0),
    ("a static mut buffer is not a literal", ENTROPY_STATIC, 0, 0),
    ("a moved buffer is not a literal", TAKEN, 0, 0),
];

const MANIFEST: &str = "[package]\nname = \"p\"\nversion = \"0.0.0\"\npublish = false\n";
const PUBLISHED: &str = "[package]\nname = \"p\"\nversion = \"0.0.0\"\n";
/// `publish = false` set for another table is not the package's own.
const ELSEWHERE: &str =
    "[package]\nname = \"p\"\nversion = \"0.0.0\"\n\n[package.metadata.wz]\npublish = false\n";
const LIB: &str = "crates/p/src/lib.rs";

/// A label, the manifest, the source, the allowance and the sentence the failure must hold.
type RefusalArm = (
    &'static str,
    &'static str,
    &'static str,
    &'static [(&'static str, usize)],
    &'static str,
);

const REFUSAL_ARMS: [RefusalArm; 7] = [
    (
        "an unlisted ungated site",
        MANIFEST,
        SHIPPED,
        &[],
        "outside any test-gated item",
    ),
    (
        "a count that rose",
        MANIFEST,
        SHIPPED,
        &[(LIB, 0)],
        "justify the new one",
    ),
    (
        "a count that fell",
        MANIFEST,
        SHIPPED,
        &[(LIB, 2)],
        "lower it",
    ),
    (
        "a row with no site",
        MANIFEST,
        SHIPPED,
        &[("crates/p/src/nope.rs", 1)],
        "drop the row",
    ),
    (
        "an exempt row in a publishable package",
        PUBLISHED,
        SHIPPED,
        &[(LIB, 1)],
        "publish = false",
    ),
    (
        "publish = false under another table",
        ELSEWHERE,
        SHIPPED,
        &[(LIB, 1)],
        "publish = false",
    ),
    (
        "an empty population",
        MANIFEST,
        "fn k() {}\n",
        &[],
        "broken scan",
    ),
];

fn rows(pairs: &[(&str, usize)]) -> BTreeMap<String, usize> {
    pairs
        .iter()
        .map(|(path, count)| (path.to_string(), *count))
        .collect()
}

/// The one-package tree the file cases and refusal arms are read in.
fn tree(manifest: &str, body: &str) -> (Corpus, Vec<String>) {
    let corpus = Corpus::in_memory([("crates/p/Cargo.toml", manifest), (LIB, body)]);
    (corpus, vec![LIB.to_string()])
}

/// A file reached only through `#[cfg(test)] mod name;` and what it declares are gated; a plain
/// sibling is not. `mod deep;` inside `t.rs` resolves under `t/`, not beside it.
fn module_resolution() -> Result<(Vec<String>, Counts), String> {
    let corpus = Corpus::in_memory([
        ("crates/p/Cargo.toml", MANIFEST),
        ("crates/p/src/lib.rs", "#[cfg(test)]\nmod t;\nmod live;\n"),
        (
            "crates/p/src/t.rs",
            "mod deep;\nfn k() { SigningKey::new(vec![1u8; 32]); }\n",
        ),
        ("crates/p/src/t/deep/mod.rs", SHIPPED),
        ("crates/p/src/live.rs", SHIPPED),
    ]);
    let files: Vec<String> = [
        "crates/p/src/lib.rs",
        "crates/p/src/t.rs",
        "crates/p/src/t/deep/mod.rs",
        "crates/p/src/live.rs",
    ]
    .map(str::to_string)
    .to_vec();
    evaluate(&corpus, &files, &rows(&[("crates/p/src/live.rs", 1)]))
}

/// An inline `#[cfg(test)] mod tests { ... }` does not gate a coincidental `tests.rs`.
fn inline_module() -> Result<(Vec<String>, Counts), String> {
    let corpus = Corpus::in_memory([
        ("crates/p/Cargo.toml", MANIFEST),
        ("crates/p/src/lib.rs", "#[cfg(test)]\nmod tests {}\n"),
        ("crates/p/src/tests.rs", SHIPPED),
    ]);
    let files = ["crates/p/src/lib.rs", "crates/p/src/tests.rs"]
        .map(str::to_string)
        .to_vec();
    evaluate(&corpus, &files, &rows(&[("crates/p/src/tests.rs", 1)]))
}

/// What each fixture finds that it should not: the script's `selftest` failure lines.
fn selftest_failures() -> Vec<String> {
    let mut failures = Vec::new();
    for (pred, want) in PREDICATE_CASES {
        let got = requires_test(pred);
        if got != want {
            let (got, want) = (py_bool(got), py_bool(want));
            failures.push(format!(
                "requires_test({}) = {got}, want {want}",
                py_str(pred)
            ));
        }
    }
    for (name, body, want_gated, want_ungated) in FILE_CASES {
        let (corpus, files) = tree(MANIFEST, body);
        match evaluate(&corpus, &files, &rows(&[(LIB, want_ungated)])) {
            Ok((_, counts)) if counts.gated == want_gated && counts.ungated == want_ungated => {}
            Ok((_, counts)) => failures.push(format!(
                "{name}: gated={} ungated={}, want gated={want_gated} ungated={want_ungated}",
                counts.gated, counts.ungated
            )),
            Err(message) => failures.push(format!("{name}: {message}")),
        }
    }
    match module_resolution() {
        Ok((_, counts)) if counts.gated == 2 && counts.ungated == 1 => {}
        Ok((_, counts)) => failures.push(format!(
            "a test-only module file and what it declares must both be gated, and a plain \
             sibling must not: gated={} ungated={}, want 2 / 1",
            counts.gated, counts.ungated
        )),
        Err(message) => failures.push(message),
    }
    match inline_module() {
        Ok((_, counts)) if counts.gated == 0 && counts.ungated == 1 => {}
        Ok((_, counts)) => failures.push(format!(
            "an inline `mod tests {{}}` must not gate a coincidental tests.rs: gated={} \
             ungated={}, want 0 / 1",
            counts.gated, counts.ungated
        )),
        Err(message) => failures.push(message),
    }
    for (label, manifest, body, exempt, needle) in REFUSAL_ARMS {
        let (corpus, files) = tree(manifest, body);
        let found = match evaluate(&corpus, &files, &rows(exempt)) {
            Ok((found, _)) => found,
            Err(message) => vec![message],
        };
        if !found.iter().any(|line| line.contains(needle)) {
            failures.push(format!(
                "{label}: no failure saying {}; got {}",
                py_str(needle),
                py_str_list(&found)
            ));
        }
    }
    failures
}

fn py_bool(value: bool) -> &'static str {
    if value {
        "True"
    } else {
        "False"
    }
}

fn selftest() -> Report {
    let failures = selftest_failures();
    let mut report = Report::default();
    if !failures.is_empty() {
        report.err("literal-key SELFTEST FAIL:");
        for line in &failures {
            report.err(format!("  - {line}"));
        }
        report.code = 1;
        return report;
    }
    report.out(format!(
        "  literal-key selftest: {} predicate case(s) + {} file case(s) + 2 module-resolution \
         case(s) + {} refusal arm(s) OK",
        PREDICATE_CASES.len(),
        FILE_CASES.len(),
        REFUSAL_ARMS.len()
    ));
    report
}

// ── the command line ────────────────────────────────────────────────────────

const USAGE: &str = "usage: literal_key_gate.py [-h] [--root ROOT] [--selftest]\n";
const HELP: &str = concat!(
    "usage: literal_key_gate.py [-h] [--root ROOT] [--selftest]\n",
    "\n",
    "options:\n",
    "  -h, --help   show this help message and exit\n",
    "  --root ROOT\n",
    "  --selftest\n",
);
const OPTS: &[Opt] = &[
    Opt {
        name: "-h",
        takes: false,
    },
    Opt {
        name: "--help",
        takes: false,
    },
    Opt {
        name: "--root",
        takes: true,
    },
    Opt {
        name: "--selftest",
        takes: false,
    },
];

// ── the script's argparse ───────────────────────────────────────────────────

/// An option string of the script's parser, in the order argparse registers them, and whether
/// its action takes one value. `-h` and `--help` come first, as argparse adds them.
struct Opt {
    name: &'static str,
    takes: bool,
}

/// What `parse_args` read: each option given, in order, with the value of one that takes one.
#[derive(Default)]
struct Args {
    given: Vec<(&'static str, Option<String>)>,
}

impl Args {
    fn flag(&self, name: &str) -> bool {
        self.given.iter().any(|(given, _)| *given == name)
    }

    fn value(&self, name: &str) -> Option<&str> {
        self.given
            .iter()
            .rev()
            .find(|(given, _)| *given == name)
            .and_then(|(_, value)| value.as_deref())
    }
}

/// How argparse classes one argument before it acts on any.
enum Class {
    /// An option of the parser, with the value attached to it (`--x=v`, `-hv`).
    Opt(usize, Option<String>),
    /// An option string the parser does not know.
    Unknown,
    /// An argument that is no option.
    Positional,
}

fn classify(arg: &str, opts: &[Opt]) -> Result<Class, String> {
    if !arg.starts_with('-') {
        return Ok(Class::Positional);
    }
    if let Some(i) = opts.iter().position(|opt| opt.name == arg) {
        return Ok(Class::Opt(i, None));
    }
    if arg.chars().count() == 1 {
        return Ok(Class::Positional);
    }
    if let Some((flag, value)) = arg.split_once('=') {
        if let Some(i) = opts.iter().position(|opt| opt.name == flag) {
            return Ok(Class::Opt(i, Some(value.to_string())));
        }
    }
    let mut tuples: Vec<(usize, Option<String>)> = Vec::new();
    if arg.starts_with("--") {
        let (prefix, explicit) = match arg.split_once('=') {
            Some((prefix, value)) => (prefix, Some(value.to_string())),
            None => (arg, None),
        };
        for (i, opt) in opts.iter().enumerate() {
            if opt.name.starts_with(prefix) {
                tuples.push((i, explicit.clone()));
            }
        }
    } else {
        let short: String = arg.chars().take(2).collect();
        let rest: String = arg.chars().skip(2).collect();
        for (i, opt) in opts.iter().enumerate() {
            if opt.name == short {
                tuples.push((i, Some(rest.clone())));
            } else if opt.name.starts_with(arg) {
                tuples.push((i, None));
            }
        }
    }
    if tuples.len() > 1 {
        let names: Vec<&str> = tuples.iter().map(|(i, _)| opts[*i].name).collect();
        return Err(format!(
            "ambiguous option: {arg} could match {}",
            names.join(", ")
        ));
    }
    if let Some((i, explicit)) = tuples.pop() {
        return Ok(Class::Opt(i, explicit));
    }
    let digits = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    let body = &arg[1..];
    let negative = digits(body)
        || body
            .split_once('.')
            .is_some_and(|(a, b)| (a.is_empty() || digits(a)) && digits(b));
    if negative || arg.contains(' ') {
        return Ok(Class::Positional);
    }
    Ok(Class::Unknown)
}

/// The name argparse gives an option's action in an error: `-h/--help` for help.
fn action_name(opt: &Opt) -> &'static str {
    if opt.name == "-h" || opt.name == "--help" {
        "-h/--help"
    } else {
        opt.name
    }
}

/// `ArgumentParser.parse_args` over a parser of options only: the options read, or the report
/// argparse ends the process with (the help, exit 0, or an error, exit 2).
fn parse_args(
    argv: &[String],
    opts: &[Opt],
    usage: &str,
    help: &str,
    prog: &str,
) -> Result<Args, Report> {
    let error = |message: &str| Report::usage_error(usage.trim_end(), prog, message);
    let mut classes = Vec::with_capacity(argv.len());
    let mut rest_positional = false;
    for arg in argv {
        if rest_positional {
            classes.push(Class::Positional);
            continue;
        }
        if arg == "--" {
            rest_positional = true;
            classes.push(Class::Unknown);
            continue;
        }
        match classify(arg, opts) {
            Ok(class) => classes.push(class),
            Err(message) => return Err(error(&message)),
        }
    }
    let mut args = Args::default();
    let mut extras: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < argv.len() {
        match &classes[i] {
            Class::Opt(index, explicit) => {
                let opt = &opts[*index];
                if opt.takes {
                    let value = match explicit {
                        Some(value) => value.clone(),
                        None => match classes.get(i + 1) {
                            Some(Class::Positional) => {
                                i += 1;
                                argv[i].clone()
                            }
                            _ => {
                                return Err(error(&format!(
                                    "argument {}: expected one argument",
                                    action_name(opt)
                                )))
                            }
                        },
                    };
                    args.given.push((opt.name, Some(value)));
                } else if let Some(value) = explicit {
                    return Err(error(&format!(
                        "argument {}: ignored explicit argument {}",
                        action_name(opt),
                        py_str(value)
                    )));
                } else if action_name(opt) == "-h/--help" {
                    let mut report = Report::default();
                    report.stdout.push_str(help);
                    return Err(report);
                } else {
                    args.given.push((opt.name, None));
                }
            }
            Class::Unknown | Class::Positional => extras.push(&argv[i]),
        }
        i += 1;
    }
    if !extras.is_empty() {
        return Err(error(&format!(
            "unrecognized arguments: {}",
            extras.join(" ")
        )));
    }
    Ok(args)
}

/// The gate.
pub struct LiteralKeyGate;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &LiteralKeyGate;

impl Gate for LiteralKeyGate {
    fn python(&self) -> &'static str {
        "scripts/lib/literal_key_gate.py"
    }

    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    fn check(&self, cx: &Context) -> Report {
        match cx.corpus() {
            Ok(corpus) => run(corpus),
            Err(e) => Report::refused(format!("literal-key: {e}")),
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let args = match parse_args(argv, OPTS, USAGE, HELP, prog(self)) {
            Ok(args) => args,
            Err(report) => return report,
        };
        if args.flag("--selftest") {
            return selftest();
        }
        let Some(root) = args.value("--root") else {
            return self.check(cx);
        };
        // `Path(args.root).resolve()`: a relative root is the working directory's.
        let given = PathBuf::from(root);
        let root = if given.is_absolute() {
            given
        } else {
            std::env::current_dir().map_or(given.clone(), |cwd| cwd.join(&given))
        };
        let same = |a: &std::path::Path, b: &std::path::Path| matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b);
        if same(&root, cx.root()) {
            return self.check(cx);
        }
        self.check(&Context::new(root))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(args: &[&str]) -> Vec<String> {
        args.iter().map(|a| a.to_string()).collect()
    }

    #[test]
    fn the_predicates_read_as_the_script_reads_them() {
        for (pred, want) in PREDICATE_CASES {
            assert_eq!(requires_test(pred), want, "{pred}");
        }
    }

    #[test]
    fn every_file_case_is_classed_as_the_script_classes_it() {
        for (name, body, want_gated, want_ungated) in FILE_CASES {
            let (corpus, files) = tree(MANIFEST, body);
            let (_, counts) = evaluate(&corpus, &files, &rows(&[(LIB, want_ungated)])).unwrap();
            assert_eq!(
                (counts.gated, counts.ungated),
                (want_gated, want_ungated),
                "{name}"
            );
            assert_eq!(counts.total, want_gated + want_ungated, "{name}");
        }
    }

    #[test]
    fn a_test_only_module_file_and_what_it_declares_are_gated() {
        let (failures, counts) = module_resolution().unwrap();
        assert_eq!((counts.gated, counts.ungated, counts.total), (2, 1, 3));
        assert_eq!(failures, Vec::<String>::new());
    }

    #[test]
    fn an_inline_tests_module_gates_no_sibling_file() {
        let (failures, counts) = inline_module().unwrap();
        assert_eq!((counts.gated, counts.ungated), (0, 1));
        assert_eq!(failures, Vec::<String>::new());
    }

    #[test]
    fn every_refusal_arm_says_its_sentence() {
        for (label, manifest, body, exempt, needle) in REFUSAL_ARMS {
            let (corpus, files) = tree(manifest, body);
            let (found, _) = evaluate(&corpus, &files, &rows(exempt)).unwrap();
            assert!(
                found.iter().any(|line| line.contains(needle)),
                "{label}: {found:?}"
            );
        }
        // The arm with a row naming no file says both things, in the script's order.
        let (corpus, files) = tree(MANIFEST, SHIPPED);
        let (found, _) = evaluate(&corpus, &files, &rows(&[("crates/p/src/nope.rs", 1)])).unwrap();
        assert_eq!(
            found,
            vec![
                "crates/p/src/lib.rs builds a SigningKey from a literal outside any test-gated \
                 item (line(s) 1). A shipped acceptor's cookie key must come from \
                 SigningKey::from_entropy -- a literal here is published with the repo."
                    .to_string(),
                "the allowance names crates/p/src/nope.rs, which has no ungated literal key site \
                 (or no longer exists) -- drop the row"
                    .to_string(),
            ]
        );
    }

    #[test]
    fn the_selftest_passes_with_the_scripts_line() {
        assert_eq!(selftest_failures(), Vec::<String>::new());
        let report = selftest();
        assert_eq!(report.code, 0);
        assert_eq!(
            report.stdout,
            "  literal-key selftest: 9 predicate case(s) + 17 file case(s) + 2 \
             module-resolution case(s) + 7 refusal arm(s) OK\n"
        );
        assert_eq!(report.stderr, "");
    }

    #[test]
    fn the_mask_keeps_byte_offsets_and_lines() {
        let text = "let s = \"\u{e9}\"; // \u{fc}\nx";
        let masked = mask(text);
        assert_eq!(masked.len(), text.len());
        assert_eq!(
            masked,
            format!("let s = {}; {}\nx", " ".repeat(4), " ".repeat(5))
        );
        assert_eq!(mask("a = '\u{e9}';"), format!("a = {};", " ".repeat(4)));
        assert_eq!(mask("fn q<'a>(s: &'a str)"), "fn q<'a>(s: &'a str)");
        assert_eq!(
            mask("x = br#\"a\"b\"#; y"),
            format!("x = {}; y", " ".repeat(9))
        );
        assert_eq!(
            mask("a /* b /* c */ d */ e"),
            format!("a {} e", " ".repeat(17))
        );
        assert_eq!(mask("c = '\\n';"), format!("c = {};", " ".repeat(4)));
    }

    /// The population of a tree: the files under `crates/` and `deploy/` with a `src`
    /// component and no `tests` one, with the named row's package unpublished.
    fn population(extra: &[(&'static str, &'static str)]) -> Corpus {
        let mut files = vec![
            (
                "crates/wz-runtime-tokio-test-support/Cargo.toml",
                "[package]\nname = \"s\"\npublish = false\n",
            ),
            (
                "crates/wz-runtime-tokio-test-support/src/sessions.rs",
                "fn a() { SigningKey::new(vec![1u8; 32]); }\nfn b() { SigningKey::new(vec![2u8; 32]); }\n",
            ),
            ("crates/a/Cargo.toml", "[package]\nname = \"a\"\n"),
            ("crates/a/src/lib.rs", GATED),
            ("crates/a/tests/it.rs", SHIPPED),
            ("crates/a/build.rs", SHIPPED),
            ("deploy/x/src/main.rs", "fn main() {}\n"),
            ("scripts/x/src/lib.rs", SHIPPED),
        ];
        files.extend_from_slice(extra);
        Corpus::in_memory(files)
    }

    #[test]
    fn a_tree_with_every_site_gated_or_named_passes_with_its_counts() {
        let report = run(&population(&[]));
        assert_eq!(report.code, 0);
        assert_eq!(
            report.stdout,
            "  literal-key: 3 literal key site(s) over 3 tracked source(s) -- 1 gated behind \
             `test` by structure, 2 exempt by a named row; no shipped path builds a cookie \
             signing key from a literal\n"
        );
        assert_eq!(report.stderr, "");
    }

    #[test]
    fn a_shipped_site_fails_on_the_line_it_is_on() {
        let report = run(&population(&[(
            "crates/b/src/lib.rs",
            "// \u{e9} \u{fc}\nfn k() { SigningKey::new(vec![7u8; 32]); }\n",
        )]));
        assert_eq!(report.code, 1);
        assert_eq!(
            report.stdout,
            "  literal-key FAIL: crates/b/src/lib.rs builds a SigningKey from a literal outside \
             any test-gated item (line(s) 2). A shipped acceptor's cookie key must come from \
             SigningKey::from_entropy -- a literal here is published with the repo.\n"
        );
    }

    #[test]
    fn an_empty_tree_is_a_broken_scan_and_a_stale_row() {
        let report = run(&Corpus::in_memory(Vec::<(&str, &str)>::new()));
        assert_eq!(report.code, 1);
        assert_eq!(
            report.stdout,
            concat!(
                "  literal-key FAIL: the allowance names ",
                "crates/wz-runtime-tokio-test-support/src/sessions.rs, which has no ungated ",
                "literal key site (or no longer exists) -- drop the row\n",
                "  literal-key FAIL: no site matched the needle anywhere in the population. A ",
                "gate with nothing to grade is not a clean tree, it is a broken scan.\n",
            )
        );
    }

    #[test]
    fn the_command_line_is_the_scripts_argparse() {
        let cx = Context::new(PathBuf::from("/nonexistent"));
        let help = LiteralKeyGate.main(&cx, &argv(&["--help"]));
        assert_eq!((help.code, help.stdout.as_str()), (0, HELP));
        let usage = "usage: literal_key_gate.py [-h] [--root ROOT] [--selftest]\n";
        let unknown = LiteralKeyGate.main(&cx, &argv(&["--bogus"]));
        assert_eq!(unknown.code, 2);
        assert_eq!(
            unknown.stderr,
            format!("{usage}literal_key_gate.py: error: unrecognized arguments: --bogus\n")
        );
        let bare = LiteralKeyGate.main(&cx, &argv(&["--root"]));
        assert_eq!(bare.code, 2);
        assert_eq!(
            bare.stderr,
            format!("{usage}literal_key_gate.py: error: argument --root: expected one argument\n")
        );
        let selftest = LiteralKeyGate.main(&cx, &argv(&["--sel"]));
        assert_eq!(selftest.code, 0);
        assert!(selftest.stdout.contains("literal-key selftest:"));
        let elsewhere = LiteralKeyGate.main(&cx, &argv(&["--root", "/nonexistent/tree"]));
        assert_eq!(elsewhere.code, 1);
        assert!(
            elsewhere.stderr.starts_with("literal-key: "),
            "{}",
            elsewhere.stderr
        );
    }
}
