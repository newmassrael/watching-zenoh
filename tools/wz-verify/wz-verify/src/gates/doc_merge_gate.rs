// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `doc-merge`: a module is documented in its own file: a `mod NAME;` whose file opens with
//! inner docs (`//!`) carries no outer doc (`///`) of its own.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! doc_merge_gate`. It is the port of the script of the same name, whose output it gave byte for
//! byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! A module is documented in its own file: a `mod NAME;` whose file opens with an inner doc carries
//! no outer doc of its own, because rustdoc reads the two as one text and resolves its links in the
//! parent's scope. A declaration at any depth of inline modules with an outer doc in the run of
//! attributes, comments and blank lines above it (`///`, `/** */`, `#[doc = ..]`, or `doc` under
//! `cfg_attr`) is a finding when the file the compiler reads the module from opens with an inner
//! doc.
//!
//! # Differences from the script
//!
//! 1. The population is the corpus's: the tracked files under `crates/` and the untracked ones
//!    git does not ignore. The script lists `git ls-files -- crates`, tracked files alone.
//! 2. Comments and literal bodies are blanked by the language's lexer (`wz_corpus::strip`), not
//!    by `rust_comments.py`.
//! 3. A corpus that cannot be read ends with `doc-merge: FAIL -- cannot grade: <error>`, the
//!    script's line for a `git ls-files` that failed.

use std::collections::{BTreeMap, HashMap};
use std::sync::LazyLock;

use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus, Literals};

use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::text::{py_str_list, py_tuple};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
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

/// The tree graded, relative to the root.
const CORPUS: &str = "crates";
/// A file under a directory of one of these names is not graded.
const SKIPPED_DIRS: [&str; 3] = ["vendor", "out", "target"];
/// Files whose `mod NAME;` the compiler looks up beside them, not under their stem.
const MOD_RS_NAMES: [&str; 4] = ["lib.rs", "main.rs", "mod.rs", "build.rs"];
/// A crate's directories whose direct `.rs` files are crate roots; `bin` counts only under
/// `src`.
const ROOT_DIRS: [&str; 4] = ["tests", "examples", "benches", "fuzz_targets"];

const VIS: &str = r"(?:pub(?:\s*\([^)]*\))?\s+)?(?:unsafe\s+)?";
const NAME: &str = r"(?:r#)?([A-Za-z_][A-Za-z0-9_]*)";

/// `mod NAME;`, in code whose comments and literals are blanked.
static MOD_DECL: LazyLock<Re> =
    LazyLock::new(|| Re::new(&format!(r"{VIS}mod\s+{NAME}\s*;"), pyre::NONE));
/// `mod NAME {`: an inline module, a directory for the declarations inside it.
static MOD_INLINE: LazyLock<Re> =
    LazyLock::new(|| Re::new(&format!(r"{VIS}mod\s+{NAME}\s*\{{"), pyre::NONE));
/// An outer doc comment opening a line: `///` (not `////`) or `/**` (not `/***` or `/**/`).
static OUTER_DOC_LINE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"(?:///(?!/)|/\*\*(?![*/]))", pyre::NONE));
/// An inner doc comment opening a line.
static INNER_DOC_LINE: LazyLock<Re> = LazyLock::new(|| Re::new(r"(?://!|/\*!)", pyre::NONE));
/// An outer attribute that is a doc: `#[doc = ..]`, or a `doc = ..` under `cfg_attr`.
static DOC_ATTR: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"#\[\s*(?:doc\s*=|cfg_attr\s*\(.*\bdoc\s*=)", pyre::S));
/// The same as an inner attribute.
static INNER_DOC_ATTR: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"#!\[\s*(?:doc\s*=|cfg_attr\s*\(.*\bdoc\s*=)", pyre::S));
/// A `#[path = ..]` attribute, and its value read from the text as written.
static PATH_ATTR: LazyLock<Re> = LazyLock::new(|| Re::new(r"#\[\s*path\s*=", pyre::NONE));
static PATH_VALUE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#"#\[\s*path\s*=\s*"([^"]*)"\s*\]"#, pyre::NONE));
/// Whether a text can hold a declaration at all; only such a text is scanned.
static ANY_DECL: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\bmod\s+(?:r#)?[A-Za-z_][A-Za-z0-9_]*\s*;", pyre::NONE));

/// One `mod NAME;` declaration, with what decides where its file is and whether its doc merges
/// with the file's.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Decl {
    line: usize,
    name: String,
    outer_doc: bool,
    path: Option<String>,
    inline: Vec<String>,
}

/// The index just past the `]` that brings `depth` to zero (none), and the depth after `text`.
fn close(text: &str, mut depth: i64) -> (Option<usize>, i64) {
    for (index, c) in text.bytes().enumerate() {
        if c == b'[' {
            depth += 1;
        } else if c == b']' {
            depth -= 1;
            if depth == 0 {
                return (Some(index + 1), 0);
            }
        }
    }
    (None, depth)
}

/// Every `mod NAME;` of `text`, each with whether an outer doc is attached to it.
fn declarations(text: &str) -> Vec<Decl> {
    let blanked = wz_corpus::strip(text, Literals::Blank);
    let raw_lines: Vec<&str> = text.split('\n').collect();
    let code_lines: Vec<&str> = blanked.split('\n').collect();
    let mut found = Vec::new();
    let mut outer = false;
    let mut path: Option<String> = None;
    let mut in_attr = false;
    let mut attr_depth = 0i64;
    let mut attr_code: Vec<String> = Vec::new();
    let mut attr_raw: Vec<&str> = Vec::new();
    let mut inline: Vec<(String, i64)> = Vec::new();
    let mut depth = 0i64;
    for (number, (raw, code)) in raw_lines.iter().zip(&code_lines).enumerate() {
        let number = number + 1;
        let mut rest: String = py::strip(code).to_string();
        if in_attr {
            attr_raw.push(raw);
        } else if rest.is_empty() && OUTER_DOC_LINE.match_(py::strip(raw)).is_some() {
            outer = true;
        }
        while !rest.is_empty() {
            if !in_attr {
                if !rest.starts_with("#[") {
                    break;
                }
                in_attr = true;
                attr_depth = 0;
                attr_code = Vec::new();
                attr_raw = vec![raw];
            }
            let (end, after) = close(&rest, attr_depth);
            attr_depth = after;
            let Some(end) = end else {
                attr_code.push(std::mem::take(&mut rest));
                continue;
            };
            attr_code.push(rest[..end].to_string());
            rest = py::strip(&rest[end..]).to_string();
            in_attr = false;
            let attribute = attr_code.join(" ");
            if DOC_ATTR.match_(&attribute).is_some() {
                outer = true;
            }
            if PATH_ATTR.match_(&attribute).is_some() {
                path = PATH_VALUE
                    .search(&attr_raw.join("\n"))
                    .map(|value| value.g(1).to_string());
            }
        }
        if !rest.is_empty() && !in_attr {
            if let Some(decl) = MOD_DECL.match_(&rest) {
                found.push(Decl {
                    line: number,
                    name: decl.g(1).to_string(),
                    outer_doc: outer,
                    path: path.clone(),
                    inline: inline.iter().map(|(name, _)| name.clone()).collect(),
                });
            } else if let Some(opened) = MOD_INLINE.match_(&rest) {
                inline.push((opened.g(1).to_string(), depth + 1));
            }
            outer = false;
            path = None;
        }
        depth += code.matches('{').count() as i64 - code.matches('}').count() as i64;
        while inline.last().is_some_and(|(_, at)| depth < *at) {
            inline.pop();
        }
    }
    found
}

/// Whether `text` opens with an inner doc: before its first item, past any licence header,
/// other comment and inner attribute.
fn has_inner_docs(text: &str) -> bool {
    let mut in_block = false;
    let mut attr_depth = 0i64;
    for raw in text.split('\n') {
        let line = py::strip(raw);
        if in_block {
            in_block = !line.contains("*/");
            continue;
        }
        if attr_depth != 0 {
            attr_depth = close(line, attr_depth).1;
            continue;
        }
        if line.is_empty() {
            continue;
        }
        if INNER_DOC_LINE.match_(line).is_some() {
            return true;
        }
        if line.starts_with("//") {
            continue;
        }
        if let Some(after) = line.strip_prefix("/*") {
            in_block = !after.contains("*/");
            continue;
        }
        if line.starts_with("#![") {
            if INNER_DOC_ATTR.match_(line).is_some() {
                return true;
            }
            attr_depth = close(line, 0).1;
            continue;
        }
        return false;
    }
    false
}

/// `PurePosixPath(p).parent`.
fn parent_of(p: &str) -> String {
    match p.rfind('/') {
        Some(0) => "/".to_string(),
        Some(at) => p[..at].to_string(),
        None => ".".to_string(),
    }
}

/// `PurePosixPath(p).name`.
fn name_of(p: &str) -> &str {
    if p == "." {
        return "";
    }
    py::basename(p)
}

/// `str(PurePosixPath(base) / part)`.
fn joined(base: &str, part: &str) -> String {
    if part.starts_with('/') || base == "." {
        part.to_string()
    } else {
        format!("{}/{part}", base.trim_end_matches('/'))
    }
}

/// Whether a `mod NAME;` of `rel` is looked up beside it (a crate root or a `mod.rs`).
fn is_mod_rs(rel: &str) -> bool {
    let parent = parent_of(rel);
    if MOD_RS_NAMES.contains(&name_of(rel)) {
        return true;
    }
    if name_of(&parent) == "bin" && name_of(&parent_of(&parent)) == "src" {
        return true;
    }
    if !ROOT_DIRS.contains(&name_of(&parent)) {
        return false;
    }
    let below = parent
        .strip_prefix(CORPUS)
        .map(|rest| rest.trim_start_matches('/'))
        .unwrap_or(&parent);
    !below.split('/').any(|part| part == "src")
}

/// The file the compiler reads `decl`'s module from, or None when no candidate exists.
fn module_file(parent: &str, decl: &Decl, exists: impl Fn(&str) -> bool) -> Option<String> {
    let here = parent_of(parent);
    let own = if is_mod_rs(parent) {
        here.clone()
    } else {
        let name = name_of(parent);
        let stem = match name.rfind('.') {
            Some(at) if at > 0 => &name[..at],
            _ => name,
        };
        joined(&here, stem)
    };
    let nested = decl.inline.iter().fold(own, |acc, part| joined(&acc, part));
    let candidates = match &decl.path {
        Some(path) => {
            let base = if decl.inline.is_empty() {
                &here
            } else {
                &nested
            };
            vec![py::normpath(&joined(base, path))]
        }
        None => vec![
            joined(&nested, &format!("{}.rs", decl.name)),
            joined(&joined(&nested, &decl.name), "mod.rs"),
        ],
    };
    candidates.into_iter().find(|c| exists(c))
}

/// (findings, declarations read) over `tree`: repository-relative path to text.
fn grade(tree: &BTreeMap<String, &str>) -> (Vec<String>, usize) {
    let mut findings = Vec::new();
    let mut read = 0;
    let mut inner: HashMap<String, bool> = HashMap::new();
    for (rel, text) in tree {
        if !ANY_DECL.is_match(text) {
            continue;
        }
        for decl in declarations(text) {
            read += 1;
            let Some(child) = module_file(rel, &decl, |p| tree.contains_key(p)) else {
                findings.push(format!(
                    "{rel}:{}: `mod {};` -- its file is in none of the places the compiler \
                     looks; this reader has lost the layout and would pass the module unread",
                    decl.line, decl.name
                ));
                continue;
            };
            if !decl.outer_doc {
                continue;
            }
            let opens = *inner
                .entry(child.clone())
                .or_insert_with(|| has_inner_docs(tree[&child]));
            if opens {
                findings.push(format!(
                    "{rel}:{}: `mod {};` carries an outer doc and {child} opens with an inner \
                     doc: rustdoc reads them as one text and resolves its links in the parent's \
                     scope; write the outer doc as a `//` comment, or move what it says into the \
                     module's doc",
                    decl.line, decl.name
                ));
            }
        }
    }
    (findings, read)
}

/// Whether a tracked path is in the population.
fn graded(rel: &str) -> bool {
    let parts: Vec<&str> = rel.split('/').filter(|p| !p.is_empty()).collect();
    let Some((name, dirs)) = parts.split_last() else {
        return false;
    };
    let suffix = match name.rfind('.') {
        Some(at) if at > 0 && at < name.len() - 1 => &name[at..],
        _ => "",
    };
    suffix == ".rs" && !dirs.iter().any(|d| SKIPPED_DIRS.contains(d))
}

/// Every graded file of the tree, path to text.
fn population(corpus: &Corpus) -> Result<BTreeMap<String, &str>, String> {
    let mut tree = BTreeMap::new();
    for (rel, entry) in corpus.entries_in(&["crates/**/*.rs"]) {
        if !entry.is_blob() || !rel.starts_with("crates/") || !graded(rel) {
            continue;
        }
        if let Some(text) = corpus.text(rel).map_err(|e| e.to_string())? {
            tree.insert(rel.clone(), text);
        }
    }
    if tree.is_empty() {
        return Err(format!("no tracked .rs file under {CORPUS}/"));
    }
    Ok(tree)
}

fn check(corpus: &Corpus) -> Report {
    let tree = match population(corpus) {
        Ok(tree) => tree,
        Err(e) => return Report::refused(format!("doc-merge: FAIL -- cannot grade: {e}")),
    };
    let (mut findings, read) = grade(&tree);
    if read == 0 {
        findings.push(format!(
            "no `mod NAME;` declaration in {} file(s); this measured nothing",
            tree.len()
        ));
    }
    let mut report = Report::default();
    if !findings.is_empty() {
        report.code = 1;
        report.err("doc-merge: FAIL");
        for line in findings {
            report.err(format!("  - {line}"));
        }
        return report;
    }
    report.out(format!(
        "doc-merge: OK -- {read} `mod NAME;` declaration(s) in {} file(s), none documented both \
         above it and in its module's file",
        tree.len()
    ));
    report
}

const LIB: &str = "crates/demo/src/lib.rs";

/// The files every fixture row starts from; a row's own files replace or add to them.
const BASE: &[(&str, &str)] = &[
    (
        "crates/demo/src/inner.rs",
        "//! Inner docs, linking [`f`] in the module.\npub fn f() {}\n",
    ),
    ("crates/demo/src/plain.rs", "pub fn g() {}\n"),
    (
        "crates/demo/src/nested/mod.rs",
        "// A licence header.\n\n#![allow(dead_code)]\n//! Nested.\n",
    ),
];

/// The finding a merged `inner` gives.
const MERGED: &[&str] = &[
    "crates/demo/src/lib.rs:2: ",
    "carries an outer doc and crates/demo/src/inner.rs opens",
];

/// A fixture row: its name, the crate root's text, its own files, and the substrings its one
/// finding carries (none for no finding).
type Row = (
    &'static str,
    &'static str,
    &'static [(&'static str, &'static str)],
    Option<&'static [&'static str]>,
);

const ROWS: &[Row] = &[
    ("a merged pair", "/// Outer.\npub mod inner;\n", &[], Some(MERGED)),
    ("an outer `//` comment", "// Outer.\npub mod inner;\n", &[], None),
    ("an inner doc alone", "pub mod inner;\n", &[], None),
    ("an outer doc alone", "/// Outer.\npub mod plain;\n", &[], None),
    ("a doc attribute", "#[doc = \"Outer.\"]\nmod inner;\n", &[], Some(MERGED)),
    (
        "a doc under cfg_attr",
        "#[cfg_attr(feature = \"a\", doc = \"Outer.\")]\nmod inner;\n",
        &[],
        Some(MERGED),
    ),
    ("a block doc", "/** Outer. */\nmod inner;\n", &[], Some(MERGED)),
    (
        "a cfg that is not a doc",
        "#[cfg_attr(docsrs, doc(cfg(feature = \"a\")))]\nmod inner;\n",
        &[],
        None,
    ),
    (
        "a doc above a cfg across lines",
        "/// Outer.\n#[cfg(all(\n    feature = \"a\",\n    feature = \"b\"\n))]\npub(crate) mod inner;\n",
        &[],
        Some(&["crates/demo/src/lib.rs:6: ", "crates/demo/src/inner.rs opens"]),
    ),
    (
        "the doc of the item before",
        "/// Of f.\npub fn f() {}\npub mod inner;\n",
        &[],
        None,
    ),
    (
        "a declaration inside a string",
        "pub const S: &str = \"\n/// Outer.\nmod inner;\n\";\n",
        &[],
        None,
    ),
    (
        "an inner doc past a header and an inner attribute",
        "/// Outer.\npub mod nested;\n",
        &[],
        Some(&["crates/demo/src/nested/mod.rs opens"]),
    ),
    (
        "the child of a file that is not a root",
        "pub mod plain;\n",
        &[
            ("crates/demo/src/plain.rs", "/// Outer.\nmod sub;\n"),
            ("crates/demo/src/plain/sub.rs", "//! Sub.\n"),
        ],
        Some(&["crates/demo/src/plain/sub.rs opens"]),
    ),
    (
        "a module directory named like a root's is not one",
        "pub mod tests;\n",
        &[
            ("crates/demo/src/tests.rs", "/// Outer.\nmod case;\n"),
            ("crates/demo/src/tests/case.rs", "//! Case.\n"),
        ],
        Some(&["crates/demo/src/tests/case.rs opens"]),
    ),
    (
        "a test target's module",
        "",
        &[
            ("crates/demo/tests/it.rs", "/// Outer.\nmod support;\n"),
            ("crates/demo/tests/support.rs", "//! Support.\n"),
        ],
        Some(&[
            "crates/demo/tests/it.rs:2: ",
            "carries an outer doc and crates/demo/tests/support.rs",
        ]),
    ),
    (
        "inside an inline module",
        "#[cfg(test)]\nmod tests {\n    /// Outer.\n    mod case;\n}\n",
        &[("crates/demo/src/tests/case.rs", "//! Case.\n")],
        Some(&[
            "crates/demo/src/lib.rs:4: ",
            "carries an outer doc and crates/demo/src/tests/case.rs",
        ]),
    ),
    (
        "after an inline module closes",
        "mod tests {\n    fn t() {}\n}\n/// Outer.\nmod inner;\n",
        &[],
        Some(&["crates/demo/src/lib.rs:5: ", "crates/demo/src/inner.rs opens"]),
    ),
    (
        "a path attribute",
        "/// Outer.\n#[path = \"elsewhere/named.rs\"]\nmod alias;\n",
        &[("crates/demo/src/elsewhere/named.rs", "//! Named.\n")],
        Some(&["crates/demo/src/elsewhere/named.rs opens"]),
    ),
    (
        "a module found nowhere",
        "mod missing;\n",
        &[],
        Some(&["none of the places the compiler looks"]),
    ),
];

/// `{**BASE, LIB: lib, **extra}`.
fn fixture_tree(
    lib: &'static str,
    extra: &[(&'static str, &'static str)],
) -> BTreeMap<String, &'static str> {
    let mut tree: BTreeMap<String, &'static str> =
        BASE.iter().map(|(p, t)| (p.to_string(), *t)).collect();
    tree.insert(LIB.to_string(), lib);
    for (p, t) in extra {
        tree.insert(p.to_string(), *t);
    }
    tree
}

/// The failure of one fixture row, if it fails.
fn row_failure(row: &Row) -> Option<String> {
    let (name, lib, extra, want) = *row;
    let (findings, _) = grade(&fixture_tree(lib, extra));
    match want {
        None if !findings.is_empty() => Some(format!(
            "{name}: want no finding, got {}",
            py_str_list(&findings)
        )),
        None => None,
        Some(want) => {
            let carries = findings.len() == 1 && want.iter().all(|part| findings[0].contains(part));
            (!carries).then(|| {
                format!(
                    "{name}: want one finding carrying {}, got {}",
                    py_tuple(want),
                    py_str_list(&findings)
                )
            })
        }
    }
}

/// The control: a clean tree is read, not skipped.
fn control_failure() -> Option<String> {
    let lib = "pub mod inner;\n// Outer.\npub mod plain;\n/// Outer.\npub mod nested;\n";
    let tree = fixture_tree(lib, &[("crates/demo/src/nested/mod.rs", "pub fn n() {}\n")]);
    let (findings, read) = grade(&tree);
    (!findings.is_empty() || read != 3).then(|| {
        format!(
            "the control: want 3 declarations read and no finding, got {read} and {}",
            py_str_list(&findings)
        )
    })
}

const POPULATION: &[(&str, bool)] = &[
    ("crates/demo/src/lib.rs", true),
    ("crates/demo/tests/it.rs", true),
    ("crates/demo/vendor/lib.rs", false),
    ("crates/demo/out/generated.rs", false),
    ("target/debug/build/x/out.rs", false),
    ("crates/demo/Cargo.toml", false),
];

fn py_bool(b: bool) -> &'static str {
    if b {
        "True"
    } else {
        "False"
    }
}

fn population_failures() -> Vec<String> {
    POPULATION
        .iter()
        .filter(|(rel, want)| graded(rel) != *want)
        .map(|(rel, want)| {
            format!(
                "the population: {rel} graded {}, want {}",
                py_bool(!want),
                py_bool(*want)
            )
        })
        .collect()
}

fn selftest() -> Report {
    let mut failures: Vec<String> = ROWS.iter().filter_map(row_failure).collect();
    failures.extend(control_failure());
    failures.extend(population_failures());
    let mut report = Report::default();
    if !failures.is_empty() {
        report.code = 1;
        for line in failures {
            report.err(format!("doc-merge: SELFTEST FAIL -- {line}"));
        }
        return report;
    }
    report.out(format!(
        "doc-merge: selftest OK -- {} fixture rows, the control and the population",
        ROWS.len()
    ));
    report
}

/// The gate.
pub struct DocMerge;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &DocMerge;

impl Gate for DocMerge {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify doc_merge_gate")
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
        match cx.corpus() {
            Ok(corpus) => check(corpus),
            Err(e) => Report::refused(format!("doc-merge: FAIL -- cannot grade: {e}")),
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    /// The script's own `main`: exactly one argument, a mode.
    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match argv {
            [mode] if mode == "--check" => self.check(cx),
            [mode] if mode == "--selftest" => self.selftest(cx),
            _ => {
                let mut report = Report {
                    code: 2,
                    ..Report::default()
                };
                report.err(
                    "usage: wz-verify doc_merge_gate --check | --selftest (a mode is required; there is \
                     no default)",
                );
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
        assert_eq!(super::GATE.name(), "doc_merge_gate");
    }

    #[test]
    fn doc_merge_holds_every_fixture_row() {
        for row in ROWS {
            assert_eq!(row_failure(row), None, "{}", row.0);
        }
    }

    #[test]
    fn doc_merge_reads_the_control_tree() {
        assert_eq!(control_failure(), None);
    }

    #[test]
    fn doc_merge_grades_its_population() {
        assert_eq!(population_failures(), Vec::<String>::new());
    }

    #[test]
    fn doc_merge_selftest_says_ok() {
        let report = selftest();
        assert_eq!(report.code, 0, "{}", report.stderr);
        assert_eq!(
            report.stdout,
            "doc-merge: selftest OK -- 19 fixture rows, the control and the population\n"
        );
    }

    #[test]
    fn doc_merge_refuses_any_argv_but_one_mode() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        for argv in [vec![], vec!["--check", "--selftest"], vec!["--list"]] {
            let argv: Vec<String> = argv.iter().map(|a| a.to_string()).collect();
            let report = GATE.main(&cx, &argv);
            assert_eq!(report.code, 2);
            assert_eq!(
                report.stderr,
                "usage: wz-verify doc_merge_gate --check | --selftest (a mode is required; there is no default)\n"
            );
        }
    }

    #[test]
    fn doc_merge_finds_a_module_file_as_the_compiler_does() {
        let decl = |name: &str, path: Option<&str>, inline: &[&str]| Decl {
            line: 1,
            name: name.to_string(),
            outer_doc: false,
            path: path.map(str::to_string),
            inline: inline.iter().map(|s| s.to_string()).collect(),
        };
        let any = |_: &str| true;
        assert_eq!(
            module_file("crates/a/src/lib.rs", &decl("m", None, &[]), any).as_deref(),
            Some("crates/a/src/m.rs")
        );
        assert_eq!(
            module_file("crates/a/src/x.rs", &decl("m", None, &["t"]), any).as_deref(),
            Some("crates/a/src/x/t/m.rs")
        );
        assert_eq!(
            module_file("crates/a/src/bin/tool.rs", &decl("m", None, &[]), any).as_deref(),
            Some("crates/a/src/bin/m.rs")
        );
        assert_eq!(
            module_file("crates/a/src/x.rs", &decl("m", Some("../y.rs"), &[]), any).as_deref(),
            Some("crates/a/y.rs")
        );
        assert!(!is_mod_rs("crates/a/src/tests/x.rs"));
        assert!(is_mod_rs("crates/a/tests/x.rs"));
    }
}
