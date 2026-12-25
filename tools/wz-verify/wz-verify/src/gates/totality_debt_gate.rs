// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `totality-debt`: the release code of the C ABI library's core crates is total, and what
//! is not yet total is a register that only shrinks.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! totality_debt_gate`. It is the port of the script of the same name, whose output it gave byte
//! for byte; that script is deleted, and the rule is this file's. Comments are removed as the
//! script removed them (`rust_comments::strip_comments`), so its line numbers, spans and counts
//! were the script's.
//!
//! # The rule
//!
//! The release code of the C ABI library's core crates is total, and what is not yet total is a
//! register that only shrinks. Root: each crate root of `CRATES` denies every lint of `LINTS`
//! outside a test build. Shape: a totality lint is allowed in one place only, an outer
//! `#[allow(..)]` of totality lints alone on a `mod` item of the crate root, under a line naming
//! its row of the register (`docs/c-abi-architecture.md`, section 7). Register: the rows and the
//! attributes agree both ways. Sites: for the lints a text read can see (`unwrap`, `expect`, the
//! panicking macros) a row lists exactly what its module's non-test source holds. Ratchet: no row
//! has an id past `LAST_ID`, and the lint cells equal `CELLS`, lowered in the commit that pays one.
//!
//! # Differences from the script
//!
//! 1. A crate's files are the corpus's (the tracked content), where the script walks the disk with
//!    `rglob`: an untracked `.rs` file under a held crate is read by the script only.
//! 2. A `#[path]` that climbs out of its directory (`..`) is resolved lexically against the corpus;
//!    the script asks the file system, which also needs each directory it passes through to exist.
//! 3. A crate root or a register that is not UTF-8 fails the gate with the corpus's error text,
//!    where the script prints Python's `UnicodeDecodeError`.
//! 4. The selftest's fixtures are in-memory corpora, not temporary directories; its cases are
//!    also the named cargo tests below.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

use super::rust_comments::strip_comments;
use super::subsystem_spawn_gate::{cfg_test_files, cfg_test_spans};
use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::text::{py_str, py_str_list};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &["the location of the tree"],
};

/// What a run of the selftest alone reads (`Gate::selftest_reads`), as its run over this
/// repository traces it.
pub const SELFTEST_READS: Reads = Reads {
    graph: false,
    paths: &[
        "crates/wz-capi-coop/src/lib.rs",
        "crates/wz-capi-pico/src/lib.rs",
        "crates/wz-capi-port/src/lib.rs",
        "crates/wz-platform/src/lib.rs",
        "crates/wz-runtime-coop/src/lib.rs",
        "crates/wz-session-core/src/lib.rs",
        "crates/wz-session-mcu/src/lib.rs",
    ],
    env: &[],
    outside: &[],
};

/// The crates whose release code is held total (the release C ABI library's core).
pub const CRATES: &[&str] = &[
    "wz-session-core",
    "wz-capi-coop",
    "wz-capi-pico",
    "wz-runtime-coop",
    "wz-session-mcu",
    "wz-capi-port",
    "wz-platform",
];

/// The register, relative to the root.
const REGISTER: &str = "docs/c-abi-architecture.md";

/// The heading of the register's section in it.
const REGISTER_HEADING: &str = "## 7. Totality debt register";

/// The totality lints, in the order a row and an attribute name them.
const LINTS: &[&str] = &[
    "indexing_slicing",
    "unwrap_used",
    "expect_used",
    "panic",
    "unreachable",
    "todo",
    "unimplemented",
    "arithmetic_side_effects",
];

/// The lints a text read decides, and the site each one is, in the script's order.
static SITE_PATTERNS: LazyLock<Vec<(&'static str, Re)>> = LazyLock::new(|| {
    [
        ("unwrap_used", r"\.\s*unwrap(?:_err)?\s*\(\s*\)"),
        ("expect_used", r"\.\s*expect(?:_err)?\s*\("),
        ("panic", r"(?<![\w])panic!\s*[(\[{]"),
        ("unreachable", r"(?<![\w])unreachable!\s*[(\[{]"),
        ("todo", r"(?<![\w])todo!\s*[(\[{]"),
        ("unimplemented", r"(?<![\w])unimplemented!\s*[(\[{]"),
    ]
    .into_iter()
    .map(|(lint, pattern)| (lint, Re::new(pattern, pyre::NONE)))
    .collect()
});

/// The last id the register gave. A row past it is debt added after the lints were switched on.
const LAST_ID: i64 = 229;

/// The register's lint cells: every lint every row lists.
const CELLS: usize = 0;

static ID_COMMENT: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^\s*// Totality debt (TD-\d{3}) \(docs/c-abi-architecture\.md section 7\)\.\s*$",
        pyre::NONE,
    )
});
static ROW: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^\|\s*(TD-\d{3})\s*\|([^|]*)\|([^|]*)\|([^|]*)\|",
        pyre::NONE,
    )
});
static ROOT_ATTR: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"#!\[\s*cfg_attr\s*\(\s*not\s*\(\s*test\s*\)\s*,\s*deny\s*\(([^()]*)\)\s*\)\s*\]",
        pyre::NONE,
    )
});
static LEVEL: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\b(allow|expect|warn)\s*\(([^()]*)\)", pyre::NONE));
static MOD_ITEM: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"(?:pub(?:\s*\([^)]*\))?\s+)?mod\s+([A-Za-z_]\w*)\s*([;{])",
        pyre::NONE,
    )
});
static MOD_DECL: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        concat!(
            r"((?:#\[[^\[\]]*(?:\[[^\[\]]*\][^\[\]]*)*\]\s*)*)",
            r"(?:pub(?:\s*\([^)]*\))?\s+)?mod\s+([A-Za-z_]\w*)\s*([;{])",
        ),
        pyre::NONE,
    )
});
static PATH_ATTR: LazyLock<Re> = LazyLock::new(|| Re::new(r#"\bpath\s*=\s*"([^"]+)""#, pyre::NONE));
static ATTR_OPEN: LazyLock<Re> = LazyLock::new(|| Re::new(r"#\s*(!?)\s*\[", pyre::NONE));
static PLAIN_ALLOW: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"#\[\s*allow\s*\(([^()]*)\)\s*\]", pyre::NONE));

/// A row of the register.
#[derive(Clone, Debug)]
struct Row {
    ident: String,
    krate: String,
    module: String,
    lints: Vec<String>,
    line: usize,
}

/// A module's allow of totality lints at its declaration.
#[derive(Clone, Debug)]
struct Allowed {
    ident: String,
    lints: Vec<String>,
    place: String,
}

/// The modules a crate root declares: the files of each subtree (non-test) declared out of line,
/// the text of each inline block.
#[derive(Default)]
struct Crate {
    files: BTreeMap<String, Vec<String>>,
    inline: BTreeMap<String, String>,
}

/// What a module declaration names: its name, the files an out-of-line one may be, the text of
/// an inline one.
type Child = (String, Vec<String>, Option<String>);

fn lint_names(group: &str) -> Vec<String> {
    group
        .split(',')
        .map(py::strip)
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .collect()
}

fn is_totality(name: &str) -> bool {
    name == "clippy::restriction"
        || name
            .strip_prefix("clippy::")
            .is_some_and(|lint| LINTS.contains(&lint))
}

fn line_of(text: &str, at: usize) -> usize {
    text[..at.min(text.len())].matches('\n').count() + 1
}

/// The index of the bracket closing the one at `start`, or the text's length.
fn match_bracket(text: &str, start: usize, open: u8, close: u8) -> usize {
    let bytes = text.as_bytes();
    let mut depth = 0i64;
    for (i, byte) in bytes.iter().enumerate().skip(start) {
        if *byte == open {
            depth += 1;
        } else if *byte == close {
            depth -= 1;
            if depth == 0 {
                return i;
            }
        }
    }
    bytes.len()
}

/// `text[a:b]` as Python slices: bounds clamped to the text.
fn slice(text: &str, a: usize, b: usize) -> &str {
    let a = a.min(text.len());
    &text[a..b.clamp(a, text.len())]
}

/// Where `part`, a slice of `text`, starts in it.
fn offset(text: &str, part: &str) -> usize {
    part.as_ptr() as usize - text.as_ptr() as usize
}

fn within(spans: &[(usize, usize)], at: usize) -> bool {
    spans.iter().any(|(a, b)| *a <= at && at <= *b)
}

/// A path as `pathlib` spells it: no empty or `.` component, `..` kept.
fn lexical(path: &str) -> String {
    path.split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect::<Vec<_>>()
        .join("/")
}

fn join(dir: &str, name: &str) -> String {
    lexical(&format!("{dir}/{name}"))
}

/// `Path.parent` of a relative path, "" for the top.
fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// `Path.with_suffix("")`.
fn without_suffix(path: &str) -> String {
    let name = file_name(path);
    match name.rfind('.') {
        Some(dot) if dot > 0 => format!("{}{}", &path[..path.len() - name.len()], &name[..dot]),
        _ => path.to_string(),
    }
}

/// The tree path of `rel` under the crate's `src`, as the file system would resolve it.
fn resolved(src: &str, rel: &str) -> String {
    py::normpath(&format!("{src}/{rel}"))
}

/// A file's text with undecodable bytes replaced, or None when the corpus has no such file.
fn text_replaced(corpus: &Corpus, path: &str) -> Option<String> {
    corpus
        .read(path)
        .ok()
        .flatten()
        .map(|bytes| py::universal_newlines(&py::decode_replace(bytes)))
}

/// The register's rows; an error is the script's `InputError` text.
fn read_register(corpus: &Corpus, shown: &str) -> Result<Vec<Row>, String> {
    let text = match corpus.text(REGISTER) {
        Ok(Some(text)) => text,
        Ok(None) => return Err(format!("no register at {shown}")),
        Err(e) => return Err(e.to_string()),
    };
    let text = py::universal_newlines(text);
    let lines = py::splitlines(&text);
    let Some(start) = lines.iter().position(|line| *line == REGISTER_HEADING) else {
        return Err(format!("{shown} has no section '{REGISTER_HEADING}'"));
    };
    let mut rows = Vec::new();
    for (offset, line) in lines[start + 1..].iter().enumerate() {
        if line.starts_with("## ") {
            break;
        }
        let Some(m) = ROW.match_(line) else {
            continue;
        };
        let lints = m
            .g(4)
            .split(',')
            .map(|name| py::strip_chars(name, " `"))
            .filter(|name| !name.is_empty())
            .map(str::to_string)
            .collect();
        rows.push(Row {
            ident: m.g(1).to_string(),
            krate: py::strip_chars(m.g(2), " `").to_string(),
            module: py::strip_chars(m.g(3), " `").to_string(),
            lints,
            line: start + 2 + offset,
        });
    }
    Ok(rows)
}

/// The modules the file `rel` (relative to `src`, its text `text`) declares outside its test
/// spans.
fn children(corpus: &Corpus, src: &str, rel: &str, text: &str) -> Vec<Child> {
    let stripped = strip_comments(text, true);
    // The literals of a `path` attribute are read where the comments are gone and they are not.
    let kept = strip_comments(text, false);
    let mut paths: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for m in MOD_DECL.finditer(&kept) {
        paths
            .entry(m.g(2).to_string())
            .or_default()
            .extend(PATH_ATTR.findall(m.g(1)));
    }
    let rootish = matches!(file_name(rel), "lib.rs" | "mod.rs");
    let child_dir = if rootish {
        parent(rel).to_string()
    } else {
        without_suffix(rel)
    };
    let skip = cfg_test_spans(&stripped);
    let decls: Vec<pyre::Caps> = MOD_DECL
        .finditer(&stripped)
        .into_iter()
        .filter(|m| !within(&skip, offset(&stripped, m.g(2))))
        .collect();
    let mut inline: Vec<(usize, usize, String)> = Vec::new();
    for m in &decls {
        if m.g(3) == "{" {
            let open = offset(&stripped, m.g(3));
            inline.push((
                open,
                match_bracket(&stripped, open, b'{', b'}'),
                m.g(2).to_string(),
            ));
        }
    }
    inline.sort();
    let mut found = Vec::new();
    for m in &decls {
        let name = m.g(2).to_string();
        if m.g(3) == "{" {
            let open = offset(&stripped, m.g(3));
            let end = match_bracket(&stripped, open, b'{', b'}');
            found.push((
                name,
                Vec::new(),
                Some(slice(&stripped, open, end + 1).to_string()),
            ));
            continue;
        }
        let at = offset(&stripped, m.g(2));
        let enclosing: Vec<&str> = inline
            .iter()
            .filter(|(a, b, _)| *a < at && at < *b)
            .map(|(_, _, n)| n.as_str())
            .collect();
        let base = enclosing
            .iter()
            .fold(child_dir.clone(), |dir, part| join(&dir, part));
        let mut candidates = vec![
            join(&base, &format!("{name}.rs")),
            join(&join(&base, &name), "mod.rs"),
        ];
        let attr_base = if enclosing.is_empty() {
            parent(rel).to_string()
        } else {
            base.clone()
        };
        for p in paths.get(&name).into_iter().flatten() {
            candidates.push(join(&attr_base, p));
        }
        let files = candidates
            .into_iter()
            .filter(|c| corpus.file(&resolved(src, c)).is_some())
            .collect();
        found.push((name, files, None));
    }
    found
}

/// The `.rs` files of the corpus under `src`, in path order.
fn sources_under<'c>(corpus: &'c Corpus, src: &str) -> Vec<&'c str> {
    let prefix = format!("{src}/");
    corpus
        .files_in(&[format!("{prefix}**/*.rs")])
        .map(|file| file.path())
        .filter(|path| path.starts_with(&prefix) && path.ends_with(".rs"))
        .collect()
}

/// The crate under `src`: each module its root declares, with the non-test files of its subtree
/// or the text of its inline block.
fn walk(corpus: &Corpus, src: &str, shown_src: &str) -> Result<Crate, String> {
    let root = "lib.rs";
    let Some(root_text) = text_replaced(corpus, &resolved(src, root)) else {
        return Err(format!("no crate root at {shown_src}/{root}"));
    };
    let test_only = cfg_test_files(corpus, &sources_under(corpus, src));
    let live = |f: &String| !test_only.contains(&resolved(src, f));
    let mut krate = Crate::default();
    for (name, files, block) in children(corpus, src, root, &root_text) {
        if let Some(block) = block {
            krate.inline.insert(name, block);
            continue;
        }
        let mut seen: Vec<String> = Vec::new();
        let mut todo: Vec<String> = files.into_iter().filter(|f| live(f)).collect();
        while let Some(rel) = todo.pop() {
            if seen.contains(&rel) {
                continue;
            }
            seen.push(rel.clone());
            let text = text_replaced(corpus, &resolved(src, &rel)).unwrap_or_default();
            for (_, more, _) in children(corpus, src, &rel, &text) {
                todo.extend(more.into_iter().filter(|f| live(f)));
            }
        }
        krate.files.entry(name).or_default().extend(seen);
    }
    Ok(krate)
}

/// How many sites of each text-read lint `text` (stripped) holds outside its test spans.
fn sites(text: &str) -> BTreeMap<&'static str, usize> {
    let skip = cfg_test_spans(text);
    let mut counts = BTreeMap::new();
    for (lint, pattern) in SITE_PATTERNS.iter() {
        let n = pattern
            .finditer(text)
            .iter()
            .filter(|m| !within(&skip, m.start()))
            .count();
        if n > 0 {
            counts.insert(*lint, n);
        }
    }
    counts
}

/// The text after an attribute and the attributes that follow it, leading space gone.
fn after_attributes(mut rest: &str) -> &str {
    loop {
        rest = py::lstrip(rest);
        if rest.starts_with("#[") {
            rest = slice(rest, match_bracket(rest, 1, b'[', b']') + 1, rest.len());
            continue;
        }
        return rest;
    }
}

/// Every allow of a totality lint in the non-test source of the crate at `src`, by module; one in
/// any other shape is a finding.
fn allows(corpus: &Corpus, src: &str, findings: &mut Vec<String>) -> BTreeMap<String, Allowed> {
    let mut found: BTreeMap<String, Allowed> = BTreeMap::new();
    let all = sources_under(corpus, src);
    let test_only = cfg_test_files(corpus, &all);
    let lib = format!("{src}/lib.rs");
    for path in all {
        if test_only.contains(path) {
            continue;
        }
        let text = text_replaced(corpus, path).unwrap_or_default();
        let stripped = strip_comments(&text, true);
        let skip = cfg_test_spans(&stripped);
        let lines = py::splitlines(&text);
        for m in ATTR_OPEN.finditer(&stripped) {
            if within(&skip, m.start()) {
                continue;
            }
            let close = match_bracket(&stripped, m.end() - 1, b'[', b']');
            let attr = slice(&stripped, m.start(), close + 1);
            let named: Vec<String> = LEVEL
                .finditer(attr)
                .iter()
                .flat_map(|level| lint_names(level.g(2)))
                .collect();
            if !named.iter().any(|n| is_totality(n)) {
                continue;
            }
            let line = line_of(&stripped, m.start());
            let place = format!("{path}:{line}");
            let flat = py::split_ws(attr).join(" ");
            let plain = PLAIN_ALLOW.fullmatch(&flat);
            let (Some(plain), true, true) = (plain, path == lib, m.g(1).is_empty()) else {
                findings.push(format!(
                    "{place}: a totality lint is allowed outside the one place it may be \
                     ({flat}); convert the code, which is what P6 asks, or name the module at its \
                     declaration in the crate root under its register row"
                ));
                continue;
            };
            let names = lint_names(plain.g(1));
            if !names.iter().all(|n| {
                n.strip_prefix("clippy::")
                    .is_some_and(|lint| LINTS.contains(&lint))
            }) {
                findings.push(format!(
                    "{place}: the allow names something but totality lints ({}); a group or \
                     another lint does not share a debt attribute",
                    names.join(", ")
                ));
                continue;
            }
            let rest = after_attributes(slice(&stripped, close + 1, stripped.len()));
            let Some(item) = MOD_ITEM.match_(rest) else {
                findings.push(format!(
                    "{place}: a totality allow is on an item that is not a module"
                ));
                continue;
            };
            let module = item.g(1).to_string();
            let above = (0..line.saturating_sub(1))
                .rev()
                .filter_map(|i| lines.get(i))
                .find(|l| !py::strip(l).is_empty())
                .copied()
                .unwrap_or("");
            let Some(ident) = ID_COMMENT.match_(above) else {
                findings.push(format!(
                    "{place}: the allow of module {module} has no line above it naming its row \
                     (// Totality debt TD-NNN (docs/c-abi-architecture.md section 7).)"
                ));
                continue;
            };
            let lints: Vec<String> = names
                .iter()
                .map(|n| n["clippy::".len()..].to_string())
                .collect();
            if let Some(previous) = found.get(&module) {
                if (previous.ident.as_str(), &previous.lints) != (ident.g(1), &lints) {
                    findings.push(format!(
                        "{place}: module {module} is allowed twice, differently ({})",
                        previous.place
                    ));
                    continue;
                }
            }
            found.insert(
                module,
                Allowed {
                    ident: ident.g(1).to_string(),
                    lints,
                    place,
                },
            );
        }
    }
    found
}

/// What a grading found: the findings, the register's rows and its lint cells.
type Graded = (Vec<String>, usize, usize);

/// The findings over the crates of `corpus` and the register in it; `shown` is the root as the
/// script prints it in an input error.
fn grade(
    corpus: &Corpus,
    shown: &str,
    crates: &[&str],
    last_id: i64,
    cells: usize,
) -> Result<Graded, String> {
    let mut findings: Vec<String> = Vec::new();
    let rows = read_register(corpus, &format!("{shown}/{REGISTER}"))?;
    let mut by_key: BTreeMap<(String, String), Row> = BTreeMap::new();
    let mut ids: BTreeSet<String> = BTreeSet::new();
    for row in &rows {
        let place = format!("{REGISTER}:{}", row.line);
        if !ids.insert(row.ident.clone()) {
            findings.push(format!("{place}: {} is given twice", row.ident));
        }
        if py::int(&row.ident[3..]).is_some_and(|n| n > last_id) {
            findings.push(format!(
                "{place}: {} is past TD-{last_id:03}, the last id the register gave; new code is \
                 total, and no debt row is added",
                row.ident
            ));
        }
        if !crates.contains(&row.krate.as_str()) {
            findings.push(format!(
                "{place}: {} names {}, which is not a held crate",
                row.ident, row.krate
            ));
        }
        let unknown: Vec<&str> = row
            .lints
            .iter()
            .filter(|n| !LINTS.contains(&n.as_str()))
            .map(String::as_str)
            .collect();
        if !unknown.is_empty() || row.lints.is_empty() {
            let listed = if unknown.is_empty() {
                "no lint".to_string()
            } else {
                unknown.join(", ")
            };
            findings.push(format!("{place}: {} lists {listed}", row.ident));
        }
        let ordered: Vec<&str> = LINTS
            .iter()
            .copied()
            .filter(|n| row.lints.iter().any(|l| l == n))
            .collect();
        if ordered != row.lints.iter().map(String::as_str).collect::<Vec<_>>() {
            findings.push(format!(
                "{place}: {} lists its lints out of the register's order",
                row.ident
            ));
        }
        let key = (row.krate.clone(), row.module.clone());
        if by_key.contains_key(&key) {
            findings.push(format!(
                "{place}: {}::{} has two rows",
                row.krate, row.module
            ));
        }
        by_key.insert(key, row.clone());
    }
    let total: usize = rows.iter().map(|row| row.lints.len()).sum();
    if total > cells {
        findings.push(format!(
            "the register holds {total} lint cells, above the {cells} the ratchet holds: debt \
             grew; convert the code instead"
        ));
    } else if total < cells {
        findings.push(format!(
            "the register holds {total} lint cells, below the {cells} the ratchet holds: lower \
             CELLS to {total} in this commit"
        ));
    }
    for name in crates {
        let src = format!("crates/{name}/src");
        let shown_src = format!("{shown}/{src}");
        let lib = match corpus.text(&format!("{src}/lib.rs")) {
            Ok(Some(text)) => text,
            Ok(None) => return Err(format!("{name}: no crate root at {shown_src}/lib.rs")),
            Err(e) => return Err(e.to_string()),
        };
        let stripped = strip_comments(&py::universal_newlines(lib), true);
        let want: BTreeSet<String> = LINTS.iter().map(|n| format!("clippy::{n}")).collect();
        let denied = ROOT_ATTR
            .finditer(&stripped)
            .iter()
            .any(|m| lint_names(m.g(1)).into_iter().collect::<BTreeSet<_>>() == want);
        if !denied {
            findings.push(format!(
                "{name}: the crate root does not deny every totality lint outside a test build \
                 (#![cfg_attr(not(test), deny({}))])",
                want.iter().cloned().collect::<Vec<_>>().join(", ")
            ));
        }
        let allowed = allows(corpus, &src, &mut findings);
        let krate = walk(corpus, &src, &shown_src)?;
        for (module, got) in &allowed {
            let Some(row) = by_key.get(&(name.to_string(), module.clone())) else {
                findings.push(format!(
                    "{}: module {module} is allowed under {}, which the register has no row for",
                    got.place, got.ident
                ));
                continue;
            };
            if (&row.ident, &row.lints) != (&got.ident, &got.lints) {
                findings.push(format!(
                    "{}: module {module} is allowed as {} ({}), and its row says {} ({})",
                    got.place,
                    got.ident,
                    got.lints.join(", "),
                    row.ident,
                    row.lints.join(", ")
                ));
            }
        }
        for ((krate_name, module), row) in &by_key {
            if krate_name == name && !allowed.contains_key(module) {
                findings.push(format!(
                    "{REGISTER}:{}: {} ({name}::{module}) allows nothing in the code; take the \
                     row off the register and lower CELLS",
                    row.line, row.ident
                ));
            }
        }
        let modules: BTreeSet<&String> = krate.files.keys().chain(krate.inline.keys()).collect();
        for module in modules {
            let texts: Vec<String> = match krate.inline.get(module) {
                Some(block) => vec![block.clone()],
                None => krate.files[module]
                    .iter()
                    .map(|rel| {
                        strip_comments(
                            &text_replaced(corpus, &resolved(&src, rel)).unwrap_or_default(),
                            true,
                        )
                    })
                    .collect(),
            };
            let mut held: BTreeMap<&str, usize> = BTreeMap::new();
            for text in &texts {
                for (lint, n) in sites(text) {
                    *held.entry(lint).or_default() += n;
                }
            }
            let generated = texts.iter().any(|text| text.contains("include!"));
            let listed: BTreeSet<&str> = allowed
                .get(module)
                .map(|a| a.lints.iter().map(String::as_str).collect())
                .unwrap_or_default();
            for (lint, n) in &held {
                if !listed.contains(lint) {
                    findings.push(format!(
                        "{name}::{module}: {n} site(s) of {lint} that nothing allows; clippy \
                         refuses them after a build: make the code total"
                    ));
                }
            }
            if !generated {
                for lint in &listed {
                    let textual = SITE_PATTERNS.iter().any(|(l, _)| l == lint);
                    if textual && !held.contains_key(lint) {
                        findings.push(format!(
                            "{name}::{module}: the row lists {lint} and the module has no site \
                             of it left; drop it from the row and the attribute, and lower CELLS"
                        ));
                    }
                }
            }
        }
    }
    Ok((findings, rows.len(), total))
}

/// The gate.
pub struct TotalityDebtGate;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &TotalityDebtGate;

const ROOT_HEAD: &str = "#![no_std]\n#![cfg_attr(\n    not(test),\n    deny(\n";
const ROOT_TAIL: &str = "    )\n)]\n";

/// The fixture's crate root, with every lint denied but those in `without`.
fn root_text(without: &[&str]) -> String {
    let lints: String = LINTS
        .iter()
        .filter(|n| !without.contains(n))
        .map(|n| format!("        clippy::{n},\n"))
        .collect();
    format!("{ROOT_HEAD}{lints}{ROOT_TAIL}")
}

/// The arguments of the selftest's fixture crate.
#[derive(Clone)]
struct Fixture {
    lib_extra: &'static str,
    debt_attr: &'static str,
    debt_comment: &'static str,
    debt_body: &'static str,
    clean_body: &'static str,
    rows: &'static str,
    root_text: Option<String>,
}

const DEBT_COMMENT: &str = "// Totality debt TD-001 (docs/c-abi-architecture.md section 7).\n";
const TWO_ROW: &str = "| TD-001 | `demo` | `debt` | `unwrap_used`, `arithmetic_side_effects` |\n";

impl Default for Fixture {
    fn default() -> Self {
        Fixture {
            lib_extra: "",
            debt_attr: "#[allow(clippy::unwrap_used, clippy::arithmetic_side_effects)]\n",
            debt_comment: DEBT_COMMENT,
            debt_body: "pub fn f(x: Option<u8>) -> u8 {\n    x.unwrap() + 1\n}\n",
            clean_body: "pub fn g(x: Option<u8>) -> u8 {\n    x.unwrap_or(0)\n}\n",
            rows: TWO_ROW,
            root_text: None,
        }
    }
}

impl Fixture {
    /// A crate `demo` with a module under debt and a clean one, and the register over them.
    fn corpus(&self) -> Corpus {
        let root = self.root_text.clone().unwrap_or_else(|| root_text(&[]));
        let lib = format!(
            "{root}{}{}pub mod debt;\npub mod clean;\n#[cfg(test)]\nmod tests;\n{}",
            self.debt_comment, self.debt_attr, self.lib_extra
        );
        let register = format!(
            "# Doc\n\n{REGISTER_HEADING}\n\n| id | crate | module | lints |\n|---|---|---|---|\n{}\n## 8. Next\n\n| TD-999 | x | y | z |\n",
            self.rows
        );
        Corpus::in_memory([
            ("crates/demo/src/lib.rs".to_string(), lib),
            (
                "crates/demo/src/debt.rs".to_string(),
                self.debt_body.to_string(),
            ),
            (
                "crates/demo/src/clean.rs".to_string(),
                self.clean_body.to_string(),
            ),
            (
                "crates/demo/src/tests.rs".to_string(),
                "fn t() {\n    Some(1).unwrap();\n}\n".to_string(),
            ),
            (REGISTER.to_string(), register),
        ])
    }
}

/// The selftest's cases: a name, the fixture, and a substring one finding carries (none: no
/// finding).
fn cases() -> Vec<(&'static str, Fixture, Option<&'static str>)> {
    let d = Fixture::default;
    vec![
        ("agrees", d(), None),
        (
            "a root without the lints",
            Fixture {
                root_text: Some("#![no_std]\n".to_string()),
                ..d()
            },
            Some("does not deny every"),
        ),
        (
            "a root missing one lint",
            Fixture {
                root_text: Some(root_text(&["todo"])),
                ..d()
            },
            Some("does not deny every"),
        ),
        (
            "an allow on an item",
            Fixture {
                clean_body: "#[allow(clippy::unwrap_used)]\npub fn g(x: Option<u8>) -> u8 {\n    x.unwrap()\n}\n",
                ..d()
            },
            Some("outside the one place"),
        ),
        (
            "an inner allow",
            Fixture {
                clean_body: "#![allow(clippy::indexing_slicing)]\npub fn g() {}\n",
                ..d()
            },
            Some("outside the one place"),
        ),
        (
            "an allow under cfg_attr",
            Fixture {
                lib_extra: "#[cfg_attr(feature = \"x\", allow(clippy::panic))]\npub mod more {}\n",
                ..d()
            },
            Some("outside the one place"),
        ),
        (
            "the restriction group",
            Fixture {
                lib_extra: "// Totality debt TD-002 (docs/c-abi-architecture.md section 7).\n#[allow(clippy::restriction)]\npub mod more {}\n",
                ..d()
            },
            Some("something but totality lints"),
        ),
        (
            "an expect of a lint",
            Fixture {
                lib_extra: "#[expect(clippy::panic)]\npub mod more {}\n",
                ..d()
            },
            Some("outside the one place"),
        ),
        (
            "an allow with no row named",
            Fixture {
                debt_comment: "",
                ..d()
            },
            Some("no line above it naming"),
        ),
        (
            "an allow mixed with another lint",
            Fixture {
                debt_attr: "#[allow(clippy::unwrap_used, dead_code)]\n",
                ..d()
            },
            Some("something but totality lints"),
        ),
        (
            "an allow the register has no row for",
            Fixture { rows: "", ..d() },
            Some("which the register has no row for"),
        ),
        (
            "a row whose lints differ",
            Fixture {
                rows: "| TD-001 | `demo` | `debt` | `unwrap_used` |\n",
                ..d()
            },
            Some("and its row says TD-001 (unwrap_used)"),
        ),
        (
            "a row with no allow in the code",
            Fixture {
                debt_attr: "#[allow(clippy::unwrap_used)]\n",
                rows: "| TD-001 | `demo` | `debt` | `unwrap_used` |\n| TD-002 | `demo` | `gone` | `panic` |\n",
                ..d()
            },
            Some("allows nothing in the code"),
        ),
        (
            "a site in a clean module",
            Fixture {
                clean_body: "pub fn g(x: Option<u8>) -> u8 {\n    x.expect(\"held\")\n}\n",
                ..d()
            },
            Some("demo::clean: 1 site(s) of expect_used that nothing allows"),
        ),
        (
            "a site the row does not list",
            Fixture {
                debt_body: "pub fn f(x: Option<u8>) -> u8 {\n    x.unwrap() + 1\n}\npub fn h() {\n    unreachable!()\n}\n",
                ..d()
            },
            Some("demo::debt: 1 site(s) of unreachable that nothing allows"),
        ),
        (
            "a listed lint with no site left",
            Fixture {
                debt_body: "pub fn f(x: Option<u8>) -> u8 {\n    x.unwrap_or(0) + 1\n}\n",
                ..d()
            },
            Some("the row lists unwrap_used and the module has no site of it left"),
        ),
        (
            "an id past the last one given",
            Fixture {
                rows: "| TD-003 | `demo` | `debt` | `unwrap_used`, `arithmetic_side_effects` |\n",
                debt_comment: "// Totality debt TD-003 (docs/c-abi-architecture.md section 7).\n",
                ..d()
            },
            Some("past TD-002"),
        ),
        (
            "cells above the ratchet",
            Fixture {
                debt_attr: "#[allow(clippy::indexing_slicing, clippy::unwrap_used, clippy::arithmetic_side_effects)]\n",
                rows: "| TD-001 | `demo` | `debt` | `indexing_slicing`, `unwrap_used`, `arithmetic_side_effects` |\n",
                ..d()
            },
            Some("above the 2 the ratchet holds"),
        ),
        (
            "cells below the ratchet",
            Fixture {
                debt_attr: "#[allow(clippy::unwrap_used)]\n",
                rows: "| TD-001 | `demo` | `debt` | `unwrap_used` |\n",
                ..d()
            },
            Some("lower CELLS to 1"),
        ),
    ]
}

/// The failure line of one case, or None when it passes.
fn case_failure(name: &str, fixture: &Fixture, want: Option<&str>) -> Option<String> {
    let findings = match grade(&fixture.corpus(), "", &["demo"], 2, 2) {
        Ok((findings, _, _)) => findings,
        Err(e) => return Some(format!("{name}: cannot grade: {e}")),
    };
    match want {
        None if !findings.is_empty() => Some(format!(
            "{name}: want no finding, got {}",
            py_str_list(&findings)
        )),
        Some(want) if !findings.iter().any(|f| f.contains(want)) => Some(format!(
            "{name}: want a finding carrying {}, got {}",
            py_str(want),
            py_str_list(&findings)
        )),
        _ => None,
    }
}

/// A generated module beside the fixture: read for unlisted sites only.
fn generated_fixture() -> Fixture {
    Fixture {
        lib_extra: concat!(
            "// Totality debt TD-002 (docs/c-abi-architecture.md section 7).\n",
            "#[allow(clippy::panic)]\n",
            "pub mod sm {\n    include!(concat!(env!(\"OUT\"), \"/sm.rs\"));\n}\n"
        ),
        rows: concat!(
            "| TD-001 | `demo` | `debt` | `unwrap_used`, `arithmetic_side_effects` |\n",
            "| TD-002 | `demo` | `sm` | `panic` |\n"
        ),
        ..Fixture::default()
    }
}

/// Every selftest failure line, over the fixtures and the real tree's crate roots.
fn selftest_failures(corpus: Option<&Corpus>) -> (Vec<String>, usize) {
    let cases = cases();
    let mut failures: Vec<String> = cases
        .iter()
        .filter_map(|(name, fixture, want)| case_failure(name, fixture, *want))
        .collect();
    let fixture = generated_fixture();
    let generated = fixture.corpus();
    match grade(&generated, "", &["demo"], 2, 3) {
        Ok((findings, rows, total)) if findings.is_empty() && (rows, total) == (2, 3) => {}
        Ok((findings, rows, total)) => failures.push(format!(
            "a generated module: want no finding over 2 rows of 3 cells, got {}, {rows}, {total}",
            py_str_list(&findings)
        )),
        Err(e) => failures.push(format!("a generated module: cannot grade: {e}")),
    }
    let mut without_register: Vec<(String, String)> = generated
        .files()
        .iter()
        .filter(|file| file.path() != REGISTER)
        .map(|file| {
            (
                file.path().to_string(),
                file.text().unwrap_or_default().to_string(),
            )
        })
        .collect();
    without_register.sort();
    if grade(&Corpus::in_memory(without_register), "", &["demo"], 2, 3).is_ok() {
        failures.push("a tree without its register is graded".to_string());
    }
    for krate in CRATES {
        let root = format!("crates/{krate}/src/lib.rs");
        if corpus.and_then(|c| c.file(&root)).is_none() {
            failures.push(format!("CRATES names {krate}, which has no crate root"));
        }
    }
    (failures, cases.len())
}

impl Gate for TotalityDebtGate {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify totality_debt_gate")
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
        let shown = cx.root().display().to_string();
        let graded = cx
            .corpus()
            .map_err(|e| e.to_string())
            .and_then(|corpus| grade(corpus, &shown, CRATES, LAST_ID, CELLS));
        let (findings, rows, total) = match graded {
            Ok(graded) => graded,
            Err(e) => return Report::refused(format!("totality-debt: FAIL -- cannot grade: {e}")),
        };
        if !findings.is_empty() {
            let mut report = Report::refused("totality-debt: FAIL");
            for line in &findings {
                report.err(format!("  - {line}"));
            }
            return report;
        }
        let mut report = Report::default();
        report.out(format!(
            "totality-debt: OK -- {} crate(s) deny the totality lints; {rows} module(s) of the \
             register still allow {total} lint cell(s), none past TD-{LAST_ID:03}",
            CRATES.len()
        ));
        report
    }

    fn selftest(&self, cx: &Context) -> Report {
        let (failures, cases) = selftest_failures(cx.corpus().ok());
        let mut report = Report::default();
        if !failures.is_empty() {
            for line in &failures {
                report.err(format!("totality-debt: SELFTEST FAIL -- {line}"));
            }
            report.code = 1;
            return report;
        }
        report.out(format!(
            "totality-debt: selftest OK -- {cases} fixture cases and the refused inputs"
        ));
        report
    }

    /// The script reads its argv by hand: exactly one of `--check` and `--selftest`.
    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match argv {
            [mode] if mode == "--check" => self.check(cx),
            [mode] if mode == "--selftest" => self.selftest(cx),
            _ => {
                let mut report = Report::refused(
                    "usage: wz-verify totality_debt_gate --check | --selftest (a mode is required; \
                     there is no default)",
                );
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
        assert_eq!(super::GATE.name(), "totality_debt_gate");
    }

    fn findings(fixture: &Fixture) -> Vec<String> {
        grade(&fixture.corpus(), "", &["demo"], 2, 2)
            .expect("the fixture grades")
            .0
    }

    #[test]
    fn totality_debt_gate_selftest_cases_each_hold() {
        for (name, fixture, want) in cases() {
            assert_eq!(case_failure(name, &fixture, want), None, "{name}");
        }
        assert_eq!(cases().len(), 19);
    }

    #[test]
    fn totality_debt_gate_agreeing_fixture_has_no_finding() {
        assert_eq!(findings(&Fixture::default()), Vec::<String>::new());
    }

    #[test]
    fn totality_debt_gate_reads_a_generated_module_for_unlisted_sites_only() {
        let graded = grade(&generated_fixture().corpus(), "", &["demo"], 2, 3).expect("grades");
        assert_eq!(graded, (Vec::new(), 2, 3));
    }

    #[test]
    fn totality_debt_gate_refuses_a_tree_without_its_register() {
        let corpus = Corpus::in_memory([("crates/demo/src/lib.rs", "")]);
        assert_eq!(
            grade(&corpus, "/r", &["demo"], 2, 2).map(|g| g.1),
            Err("no register at /r/docs/c-abi-architecture.md".to_string())
        );
    }

    #[test]
    fn totality_debt_gate_names_the_place_of_a_misplaced_allow() {
        let fixture = Fixture {
            clean_body: "#![allow(clippy::indexing_slicing)]\npub fn g() {}\n",
            ..Fixture::default()
        };
        assert_eq!(
            findings(&fixture),
            [concat!(
                "crates/demo/src/clean.rs:1: a totality lint is allowed outside the one place it ",
                "may be (#![allow(clippy::indexing_slicing)]); convert the code, which is what P6 ",
                "asks, or name the module at its declaration in the crate root under its register row"
            )]
        );
    }

    #[test]
    fn totality_debt_gate_counts_sites_outside_test_spans() {
        let text = "fn a() { x.unwrap(); panic!(\"no\"); }\n#[cfg(test)]\nmod t { fn b() { y.unwrap(); } }\n";
        let counts = sites(&strip_comments(text, true));
        assert_eq!(counts.get("unwrap_used"), Some(&1));
        assert_eq!(counts.get("panic"), Some(&1));
        assert_eq!(counts.get("expect_used"), None);
    }

    #[test]
    fn totality_debt_gate_main_refuses_anything_but_one_mode() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        for argv in [&[][..], &["--check", "--selftest"][..], &["--chec"][..]] {
            let argv: Vec<String> = argv.iter().map(|a| a.to_string()).collect();
            let report = TotalityDebtGate.main(&cx, &argv);
            assert_eq!(report.code, 2);
            assert_eq!(
                report.stderr,
                "usage: wz-verify totality_debt_gate --check | --selftest (a mode is required; there is no default)\n"
            );
        }
    }
}
