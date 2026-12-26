// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `subsystem-spawn`: a production task names the subsystem it runs on.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh subsystem_spawn_gate`.
//! It is the port of the script of the same name, whose output it gave byte for byte; that script
//! is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! A production task names the subsystem it runs on, so `WZ_RUNTIME` paces a running node.
//! Production is `crates/*/src/**.rs` minus the items and files whose `cfg` requires a test build,
//! and minus the substrate that defines spawning (`wz-runtime-tokio`'s `runtime_impl.rs` and
//! `runtime_pool.rs`). Ambient spawns (`tokio::spawn`, `tokio::task::spawn`,
//! `tokio::task::spawn_blocking`, `TokioRuntime.spawn`, and a spawn handed `Handle::current()`)
//! must be none; named ones (`WzRuntime::<Subsystem>.` and `PartitionedRuntime::<CONST>.` with
//! `spawn`, `spawn_blocking` or `handle`) must reach every subsystem the `WzRuntime` enum declares,
//! a set rather than a count. A handle bound first and passed later is out of its reach.
//!
//! # Differences from the script
//!
//! 1. Comments are blanked by the language's lexer (`SourceFile::stripped`), not removed by
//!    `rust_comments.strip_comments`: a pattern that the Python matched across a comment with
//!    nothing around it (`tokio::spawn/**/(`) is no match here. Line numbers agree.
//! 2. The population is the corpus's: tracked files and the untracked ones git does not ignore,
//!    where the Python globs the disk (an ignored `crates/x/src/y.rs` is read by the Python only).
//! 3. A file that is not UTF-8 is read with its invalid bytes replaced; the Python dies on it
//!    with a traceback.
//! 4. A selftest failure of the file-level arm names the fixture's path relative to the fixture,
//!    where the Python names its temporary directory.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use wz_corpus::argparse::{Arg, Cli};
use wz_corpus::pyre::{self, Re};
use wz_corpus::{strip, Corpus, Literals};

use crate::gate::{prog, Context, Gate, Origin, Reads, Report};
use crate::text::{py_str, py_str_list};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &[],
};

/// The two modules that define spawning, excluded by identity.
const SUBSTRATE: [&str; 2] = [
    "crates/wz-runtime-tokio/src/runtime_impl.rs",
    "crates/wz-runtime-tokio/src/runtime_pool.rs",
];

/// The module that declares the subsystems.
const SUBSYSTEM_SOURCE: &str = "crates/wz-runtime-tokio/src/runtime_pool.rs";

static SUBSYSTEM_ENUM_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"pub enum WzRuntime \{(.*?)\n\}", pyre::S));
static SUBSYSTEM_VARIANT_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^\s{4}([A-Z][A-Za-z0-9]*),", pyre::M));

/// A task put on whichever runtime is current.
static AMBIENT_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        concat!(
            r"(?<![\w:])(?:tokio::spawn|tokio::task::spawn|tokio::task::spawn_blocking",
            r"|TokioRuntime\s*\.\s*spawn)\s*\(",
            r"|(?<![\w])spawn(?:_on|_blocking)?\s*\(\s*(?:tokio::runtime::)?Handle::current\(\)",
        ),
        pyre::NONE,
    )
});

/// A site that names its subsystem.
static NAMED_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        concat!(
            r"(?<![\w])(?:WzRuntime::([A-Z][A-Za-z0-9]*)|PartitionedRuntime::([A-Z][A-Z0-9_]*))",
            r"\s*\.\s*(?:spawn(?:_blocking)?|handle)\s*\(",
        ),
        pyre::NONE,
    )
});

static CONST_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"pub const ([A-Z][A-Z0-9_]*): Self = Self::new\(WzRuntime::([A-Z][A-Za-z0-9]*)\);",
        pyre::NONE,
    )
});

static CFG_COMBINATOR_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"(all|any)\s*\((.*)\)", pyre::S));
static CFG_OPEN_RE: LazyLock<Re> = LazyLock::new(|| Re::new(r"#\[cfg\(", pyre::NONE));
// A line comment between the cfg and the `mod` is still the same item's.
static TEST_MOD_DECL_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"\s*(?:(?:#\[[^\]]*\]|//[^\n]*)\s*)*(?:pub(?:\([^)]*\))?\s+)?mod\s+([A-Za-z_][A-Za-z0-9_]*)\s*;",
        pyre::NONE,
    )
});
static PLAIN_MOD_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^[ \t]*(?:pub(?:\([^)]*\))?[ \t]+)?mod\s+([A-Za-z_][A-Za-z0-9_]*)\s*;",
        pyre::M,
    )
});

/// The comma-separated arguments of a cfg combinator, at depth zero only.
fn split_top(args: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let (mut depth, mut start) = (0i32, 0usize);
    for (i, ch) in args.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(&args[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&args[start..]);
    parts
        .into_iter()
        .map(wz_corpus::py::strip)
        .filter(|p| !p.is_empty())
        .collect()
}

/// Whether a `cfg(...)` predicate holds only in a test build.
pub fn cfg_requires_test(predicate: &str) -> bool {
    let p = wz_corpus::py::strip(predicate);
    if p == "test" {
        return true;
    }
    let Some(m) = CFG_COMBINATOR_RE.fullmatch(p) else {
        return false;
    };
    let args = split_top(m.g(2));
    if m.g(1) == "all" {
        return args.iter().any(|a| cfg_requires_test(a));
    }
    !args.is_empty() && args.iter().all(|a| cfg_requires_test(a))
}

/// Every `#[cfg(<predicate>)]` attribute whose predicate requires a test build, as (start, end).
fn test_cfg_attrs(text: &str) -> Vec<(usize, usize)> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    for m in CFG_OPEN_RE.finditer(text) {
        let (mut depth, mut j) = (1i32, m.end());
        while j < bytes.len() && depth > 0 {
            match bytes[j] {
                b'(' => depth += 1,
                b')' => depth -= 1,
                _ => {}
            }
            j += 1;
        }
        if depth == 0 && text[j..].starts_with(']') && cfg_requires_test(&text[m.end()..j - 1]) {
            out.push((m.start(), j + 1));
        }
    }
    out
}

/// The spans of every item under a cfg that requires a test build, by brace matching.
pub fn cfg_test_spans(text: &str) -> Vec<(usize, usize)> {
    let bytes = text.as_bytes();
    let mut spans = Vec::new();
    for (start, end) in test_cfg_attrs(text) {
        let brace = find_from(text, "{", end);
        let semi = item_semicolon(bytes, end);
        if let Some(semi) = semi {
            if brace.is_none_or(|b| semi < b) {
                spans.push((start, semi + 1));
                continue;
            }
        }
        let Some(open) = brace else {
            continue;
        };
        let (mut depth, mut j) = (0i32, open);
        while j < bytes.len() {
            match bytes[j] {
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
            j += 1;
        }
        spans.push((start, j));
    }
    spans
}

/// The first `;` from `from` that ends an item: one between square brackets parts an array
/// type's length from its element (`[u8; 4]`), and ends nothing.
fn item_semicolon(bytes: &[u8], from: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (at, byte) in bytes.iter().enumerate().skip(from) {
        match byte {
            b'[' => depth += 1,
            b']' => depth -= 1,
            b';' if depth <= 0 => return Some(at),
            _ => {}
        }
    }
    None
}

/// `text.find(needle, from)`.
fn find_from(text: &str, needle: &str, from: usize) -> Option<usize> {
    text.get(from..)?.find(needle).map(|i| i + from)
}

/// The out-of-line modules declared under a cfg that requires a test build.
fn cfg_test_mod_decls(text: &str) -> Vec<String> {
    test_cfg_attrs(text)
        .into_iter()
        .filter_map(|(_, end)| {
            TEST_MOD_DECL_RE
                .match_(&text[end..])
                .map(|m| m.g(1).to_string())
        })
        .collect()
}

/// The parent directory of a relative path, "" at the top.
fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_string()
    } else {
        format!("{dir}/{name}")
    }
}

/// The file a `mod <name>;` in `declarer` resolves to, in either of Rust's spellings.
fn module_file(corpus: &Corpus, declarer: &str, name: &str) -> Option<String> {
    let file = declarer.rsplit('/').next().unwrap_or(declarer);
    let base = if matches!(file, "mod.rs" | "lib.rs" | "main.rs") {
        parent(declarer).to_string()
    } else {
        declarer.strip_suffix(".rs").unwrap_or(declarer).to_string()
    };
    [
        join(&base, &format!("{name}.rs")),
        join(&join(&base, name), "mod.rs"),
    ]
    .into_iter()
    .find(|cand| corpus.file(cand).is_some())
}

/// Every source file that exists only under `#[cfg(test)]`, transitively.
pub fn cfg_test_files(corpus: &Corpus, roots: &[&str]) -> BTreeSet<String> {
    let text = |path: &str| -> String {
        corpus
            .text(path)
            .ok()
            .flatten()
            .unwrap_or_default()
            .to_string()
    };
    let mut frontier: Vec<String> = Vec::new();
    for path in roots {
        for name in cfg_test_mod_decls(&text(path)) {
            if let Some(child) = module_file(corpus, path, &name) {
                frontier.push(child);
            }
        }
    }
    let mut seen = BTreeSet::new();
    while let Some(path) = frontier.pop() {
        if !seen.insert(path.clone()) {
            continue;
        }
        let body = text(&path);
        for m in PLAIN_MOD_RE.finditer(&body) {
            if let Some(child) = module_file(corpus, &path, m.g(1)) {
                frontier.push(child);
            }
        }
    }
    seen
}

/// Every `crates/*/src/**.rs` outside the substrate and the whole-file test modules, sorted.
fn production_sources(corpus: &Corpus) -> Vec<String> {
    let all: Vec<&str> = corpus
        .files_in(&["crates/*/src/**/*.rs"])
        .map(|f| f.path())
        .filter(|p| {
            let parts: Vec<&str> = p.split('/').collect();
            parts.len() >= 4 && parts[0] == "crates" && parts[2] == "src" && p.ends_with(".rs")
        })
        .collect();
    let excluded = cfg_test_files(corpus, &all);
    all.into_iter()
        .filter(|p| !SUBSTRATE.contains(p) && !excluded.contains(*p))
        .map(str::to_string)
        .collect()
}

/// Matches outside comments and outside test-only items, with 1-based lines, over text whose
/// comments are already blanked.
fn scan_stripped<'t>(stripped: &'t str, pattern: &Re) -> Vec<(usize, pyre::Caps<'t>)> {
    let skip = cfg_test_spans(stripped);
    pattern
        .finditer(stripped)
        .into_iter()
        .filter(|m| !skip.iter().any(|(a, b)| *a <= m.start() && m.start() <= *b))
        .map(|m| (stripped[..m.start()].matches('\n').count() + 1, m))
        .collect()
}

/// [`scan_stripped`] of raw source text.
fn scan_count(text: &str, pattern: &Re) -> usize {
    scan_stripped(&strip(text, Literals::Keep), pattern).len()
}

/// The subsystems `WzRuntime` declares, or the line the script exits with.
fn declared_subsystems(corpus: &Corpus) -> Result<BTreeSet<String>, String> {
    let stripped = source(corpus)?;
    let Some(body) = SUBSYSTEM_ENUM_RE.search(&stripped) else {
        return Err(format!(
            "subsystem-spawn FAIL: cannot find `pub enum WzRuntime` in {SUBSYSTEM_SOURCE}; this gate must not report on a partition it cannot read"
        ));
    };
    let variants: BTreeSet<String> = SUBSYSTEM_VARIANT_RE
        .finditer(body.g(1))
        .iter()
        .map(|m| m.g(1).to_string())
        .collect();
    if variants.is_empty() {
        return Err("subsystem-spawn FAIL: `WzRuntime` declares no variant".to_string());
    }
    Ok(variants)
}

/// The subsystem source with its comments blanked.
fn source(corpus: &Corpus) -> Result<String, String> {
    match corpus.file(SUBSYSTEM_SOURCE) {
        Some(file) => file
            .stripped(Literals::Keep)
            .map(str::to_string)
            .map_err(|e| format!("subsystem-spawn FAIL: {e}")),
        None => Err(format!(
            "subsystem-spawn FAIL: {SUBSYSTEM_SOURCE}: No such file or directory"
        )),
    }
}

/// `{constant: subsystem}` of `PartitionedRuntime`'s constants, in source order.
fn const_map(corpus: &Corpus) -> Result<Vec<(String, String)>, String> {
    let stripped = source(corpus)?;
    let mut out: Vec<(String, String)> = Vec::new();
    for m in CONST_RE.finditer(&stripped) {
        let (c, v) = (m.g(1).to_string(), m.g(2).to_string());
        match out.iter_mut().find(|(k, _)| *k == c) {
            Some(slot) => slot.1 = v,
            None => out.push((c, v)),
        }
    }
    Ok(out)
}

/// The gate.
pub struct SubsystemSpawn;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &SubsystemSpawn;

const CLI: Cli = Cli::new(&[
    Arg::flag(&["--verbose"], "verbose"),
    Arg::flag(&["--selftest"], "selftest"),
]);

impl SubsystemSpawn {
    fn run(&self, cx: &Context, verbose: bool) -> Report {
        let corpus = match cx.corpus() {
            Ok(corpus) => corpus,
            Err(e) => return Report::refused(format!("subsystem-spawn FAIL: {e}")),
        };
        let declared = match declared_subsystems(corpus) {
            Ok(declared) => declared,
            Err(message) => return Report::refused(message),
        };
        let consts = match const_map(corpus) {
            Ok(consts) => consts,
            Err(message) => return Report::refused(message),
        };
        let unknown: Vec<String> = consts
            .iter()
            .filter(|(_, v)| !declared.contains(v))
            .map(|(c, v)| format!("{}: {}", py_str(c), py_str(v)))
            .collect();
        if !unknown.is_empty() {
            return Report::refused(format!(
                "subsystem-spawn FAIL: `PartitionedRuntime` constant(s) {{{}}} name a subsystem `WzRuntime` does not declare",
                unknown.join(", ")
            ));
        }
        let mut ambient: Vec<String> = Vec::new();
        let mut reached: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut named_total = 0usize;
        for rel in production_sources(corpus) {
            let Some(file) = corpus.file(&rel) else {
                continue;
            };
            let stripped = match file.stripped(Literals::Keep) {
                Ok(text) => text,
                Err(e) => return Report::refused(format!("subsystem-spawn FAIL: {e}")),
            };
            for (line, _) in scan_stripped(stripped, &AMBIENT_RE) {
                ambient.push(format!("{rel}:{line}"));
            }
            for (line, m) in scan_stripped(stripped, &NAMED_RE) {
                let variant = match m.get(1) {
                    Some(v) if !v.is_empty() => Some(v.to_string()),
                    _ => consts
                        .iter()
                        .find(|(c, _)| c == m.get(2).unwrap_or(""))
                        .map(|(_, v)| v.clone()),
                };
                let Some(variant) = variant.filter(|v| declared.contains(v)) else {
                    return Report::refused(format!(
                        "subsystem-spawn FAIL: {rel}:{line} names `{}`, which resolves to no declared subsystem",
                        m.whole()
                    ));
                };
                reached
                    .entry(variant)
                    .or_default()
                    .push(format!("{rel}:{line}"));
                named_total += 1;
            }
        }
        let mut failures: Vec<String> = Vec::new();
        if !ambient.is_empty() {
            failures.push(format!(
                "{} production spawn(s) name no subsystem, so they land on whichever runtime is ambient and `WZ_RUNTIME` cannot pace them: {}",
                ambient.len(),
                ambient.join(", ")
            ));
        }
        if named_total == 0 {
            failures.push(
                "no production spawn names a subsystem at all — the partition has no caller, which is the state this gate exists to refuse (and is why an empty ambient sweep alone must not report green)"
                    .to_string(),
            );
        }
        let unreached: Vec<&String> = declared
            .iter()
            .filter(|v| !reached.contains_key(*v))
            .collect();
        if !unreached.is_empty() {
            failures.push(format!(
                "declared subsystem(s) {} are reached by no production spawn; zenoh names all {} of its own, so a partition this narrow is one wz does not have",
                py_str_list(&unreached),
                declared.len()
            ));
        }
        let mut report = Report::default();
        if verbose || !failures.is_empty() {
            let counts: Vec<String> = declared
                .iter()
                .map(|v| format!("{v}={}", reached.get(v).map_or(0, Vec::len)))
                .collect();
            report.out(format!(
                "  subsystem-spawn: {named_total} named production spawn(s) over {} subsystem(s) {}; {} ambient",
                declared.len(),
                counts.join(", "),
                ambient.len()
            ));
        }
        if verbose {
            for (variant, sites) in &reached {
                for site in sites {
                    report.out(format!("    {variant}: {site}"));
                }
            }
        }
        if !failures.is_empty() {
            report.code = 1;
            report.err("subsystem-spawn FAIL:");
            for line in failures {
                report.err(format!("  - {line}"));
            }
        }
        report
    }
}

impl Gate for SubsystemSpawn {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify subsystem_spawn_gate")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    fn check(&self, cx: &Context) -> Report {
        self.run(cx, false)
    }

    fn selftest(&self, cx: &Context) -> Report {
        let corpus = match cx.corpus() {
            Ok(corpus) => corpus,
            Err(e) => return Report::refused(format!("subsystem-spawn FAIL: {e}")),
        };
        let consts = match const_map(corpus) {
            Ok(consts) => consts,
            Err(message) => return Report::refused(message),
        };
        let declared = match declared_subsystems(corpus) {
            Ok(declared) => declared,
            Err(message) => return Report::refused(message),
        };
        let mut failures = text_case_failures();
        failures.extend(file_case_failures());
        let values: BTreeSet<&String> = consts.iter().map(|(_, v)| v).collect();
        let missing: Vec<&String> = declared.iter().filter(|v| !values.contains(v)).collect();
        if !missing.is_empty() {
            failures.push(format!(
                "`PartitionedRuntime` has no constant for subsystem(s) {}, so a call site spelling them that way would resolve to nothing",
                py_str_list(&missing)
            ));
        }
        let mut report = Report::default();
        if !failures.is_empty() {
            report.code = 1;
            report.err("subsystem-spawn SELFTEST FAIL:");
            for line in failures {
                report.err(format!("  - {line}"));
            }
            return report;
        }
        report.out(format!(
            "  subsystem-spawn selftest: {} text case(s) + 5 file-level case(s) OK",
            CASES.len()
        ));
        report
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let prog = prog(self);
        let args = match CLI.parse(prog, argv) {
            Ok(args) => args,
            Err(stop) => return stop.into(),
        };
        if args.flag("selftest") {
            return self.selftest(cx);
        }
        self.run(cx, args.flag("verbose"))
    }

    fn cli(&self) -> Cli {
        CLI
    }
}

/// (name, source, ambient hits, named hits): the selftest's text cases, in its order.
const CASES: &[(&str, &str, usize, usize)] = &[
    ("bare tokio spawn", "fn f() { tokio::spawn(g()); }", 1, 0),
    (
        "commented-out spawn",
        "fn f() { /* tokio::spawn(g()); */ let _ = 1; }",
        0,
        0,
    ),
    (
        "doc comment naming the spelling",
        "/// was `tokio::spawn(fut)` before R2366\nfn f() {}",
        0,
        0,
    ),
    (
        "under cfg(test)",
        "#[cfg(test)]\nmod t {\n    fn f() { tokio::spawn(g()); }\n}",
        0,
        0,
    ),
    (
        "under cfg(all(test, feature)), which is test-only as well",
        "#[cfg(all(test, feature = \"engine-tokio\"))]\nmod t {\n    fn f() { tokio::spawn(g()); }\n}",
        0,
        0,
    ),
    (
        "after a test-only item with no body, whose span ends at its own `;`",
        "#[cfg(test)]\ntype T = u8;\nfn f() { tokio::spawn(g()); }",
        1,
        0,
    ),
    (
        "under cfg(any(test, feature)), which a production build can hold",
        "#[cfg(any(test, feature = \"x\"))]\nfn f() { tokio::spawn(g()); }",
        1,
        0,
    ),
    (
        "under cfg(not(test)), which is production",
        "#[cfg(not(test))]\nfn f() { tokio::spawn(g()); }",
        1,
        0,
    ),
    (
        "a bodiless test item does not take the next block with it",
        "#[cfg(test)]\nmod tests;\nfn f() { tokio::spawn(g()); }",
        1,
        0,
    ),
    ("named by enum", "fn f() { WzRuntime::Rx.spawn(g()); }", 0, 1),
    (
        "named by constant",
        "fn f() { PartitionedRuntime::ACCEPTOR.spawn(g()); }",
        0,
        1,
    ),
    (
        "blocking, named",
        "fn f() { WzRuntime::Application.spawn_blocking(g); }",
        0,
        1,
    ),
    (
        "path-qualified is the same reach",
        "fn f() { crate::runtime_pool::WzRuntime::Net.spawn(g()); }",
        0,
        1,
    ),
    (
        "a longer identifier ending in the type name is NOT",
        "fn f() { MyWzRuntime::Net.spawn(g()); }",
        0,
        0,
    ),
    (
        "naming a subsystem's handle is naming it",
        "fn f() { WzRuntime::Tx.handle().clone() }",
        0,
        1,
    ),
    (
        "handle parameter is neither",
        "fn f(h: tokio::runtime::Handle) { h.spawn(g()); }",
        0,
        0,
    ),
    (
        "TokioRuntime is ambient",
        "fn f() { TokioRuntime.spawn(g()); }",
        1,
        0,
    ),
    (
        "ambient blocking spawn",
        "fn f() { tokio::task::spawn_blocking(g); }",
        1,
        0,
    ),
    (
        "a delegation fed the current handle is ambient",
        "fn f() { Self::spawn_on(tokio::runtime::Handle::current(), rx, t) }",
        1,
        0,
    ),
    (
        "a delegation fed a named handle is not",
        "fn f() { Self::spawn_on(WzRuntime::Tx.handle().clone(), rx, t) }",
        0,
        1,
    ),
    (
        "capturing a handle to enter() is not a task placement",
        "fn f() { let _g = tokio::runtime::Handle::current().enter(); }",
        0,
        0,
    ),
];

fn text_case_failures() -> Vec<String> {
    CASES
        .iter()
        .filter_map(|(name, src, want_ambient, want_named)| {
            let got_ambient = scan_count(src, &AMBIENT_RE);
            let got_named = scan_count(src, &NAMED_RE);
            (got_ambient != *want_ambient || got_named != *want_named).then(|| {
                format!(
                    "{name}: expected ambient={want_ambient} named={want_named}, got ambient={got_ambient} named={got_named}"
                )
            })
        })
        .collect()
}

/// The fixture tree of the file-level arm.
fn file_fixture() -> Corpus {
    Corpus::in_memory([
        (
            "mod.rs",
            "#[cfg(test)]\nmod tests;\n#[cfg(all(test, feature = \"x\"))]\n#[path = \"featured.rs\"]\nmod featured;\nmod other;\n",
        ),
        ("featured.rs", "fn f() { tokio::spawn(g()); }\n"),
        ("tests.rs", "fn f() { tokio::spawn(g()); }\n"),
        ("other.rs", "fn f() { WzRuntime::Rx.spawn(g()); }\n"),
        ("sub.rs", "#[cfg(test)]\nmod inner;\n"),
        ("sub/inner.rs", "mod leaf;\n"),
        ("sub/inner/leaf/mod.rs", "fn f() { tokio::spawn(g()); }\n"),
    ])
}

fn file_case_failures() -> Vec<String> {
    let found = cfg_test_files(&file_fixture(), &["mod.rs", "sub.rs"]);
    let mut failures = Vec::new();
    for (want, label) in [
        ("tests.rs", "a whole-file cfg(test) module is excluded"),
        (
            "featured.rs",
            "a whole-file cfg(all(test, ..)) module is excluded too",
        ),
        ("sub/inner.rs", "the foo.rs/foo/ spelling resolves too"),
        ("sub/inner/leaf/mod.rs", "exclusion is transitive"),
    ] {
        if !found.contains(want) {
            failures.push(format!("{label}: {want} was not excluded"));
        }
    }
    if found.contains("other.rs") {
        failures.push(
            "a plain `mod other;` must stay production -- excluding it would make this gate report green by emptying its own population"
                .to_string(),
        );
    }
    failures
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "subsystem_spawn_gate");
    }

    fn real_shape() -> Corpus {
        Corpus::in_memory([
            (
                SUBSYSTEM_SOURCE,
                "pub enum WzRuntime {\n    /// the app\n    Application,\n    Rx,\n}\n\
                 impl PartitionedRuntime {\n    pub const APPLICATION: Self = Self::new(WzRuntime::Application);\n\
                 pub const RX: Self = Self::new(WzRuntime::Rx);\n}\n",
            ),
            (
                "crates/a/src/lib.rs",
                "#[cfg(test)]\nmod tests;\nfn f() { WzRuntime::Rx.spawn(g()); }\n\
                 fn h() { PartitionedRuntime::APPLICATION.spawn(g()); }\n",
            ),
            ("crates/a/src/tests.rs", "fn t() { tokio::spawn(g()); }\n"),
            (
                "crates/wz-runtime-tokio/src/runtime_impl.rs",
                "fn s() { tokio::spawn(g()); }\n",
            ),
        ])
    }

    #[test]
    fn subsystem_spawn_gate_text_cases_hold() {
        assert_eq!(text_case_failures(), Vec::<String>::new());
        assert_eq!(CASES.len(), 21);
    }

    #[test]
    fn subsystem_spawn_gate_file_level_cases_hold() {
        assert_eq!(file_case_failures(), Vec::<String>::new());
    }

    #[test]
    fn subsystem_spawn_gate_reads_a_cfg_predicate_by_its_structure() {
        assert!(cfg_requires_test("test"));
        assert!(cfg_requires_test("all(test, feature = \"x\")"));
        assert!(cfg_requires_test("any(test, all(test, unix))"));
        assert!(!cfg_requires_test("any(test, feature = \"x\")"));
        assert!(!cfg_requires_test("not(test)"));
        assert!(!cfg_requires_test("any()"));
    }

    #[test]
    fn subsystem_spawn_gate_reads_the_subsystems_and_their_constants() {
        let corpus = real_shape();
        let declared = declared_subsystems(&corpus).unwrap();
        assert_eq!(
            declared.into_iter().collect::<Vec<_>>(),
            ["Application", "Rx"]
        );
        assert_eq!(
            const_map(&corpus).unwrap(),
            [
                ("APPLICATION".to_string(), "Application".to_string()),
                ("RX".to_string(), "Rx".to_string())
            ]
        );
    }

    #[test]
    fn subsystem_spawn_gate_leaves_out_the_substrate_and_a_whole_file_test_module() {
        let corpus = real_shape();
        assert_eq!(production_sources(&corpus), ["crates/a/src/lib.rs"]);
    }

    /// A test's function that names an array type before its body is a test's to its closing
    /// brace, and what follows it is not; an item with no body ends at its own semicolon. Turned
    /// red by a span ended at the array's.
    #[test]
    fn an_array_type_in_a_test_items_signature_does_not_end_its_span() {
        let item =
            "#[cfg(test)]\nfn on(of: [u64; 2]) -> (u64, [bool; 2]) {\n    of.expect(\"x\")\n}";
        let text = format!("{item}\nfn kept() {{}}\n");
        assert_eq!(cfg_test_spans(&text), [(0, item.len() - 1)]);
        let constant = "#[cfg(test)]\nconst ROWS: [u8; 2] = [0; 2];";
        let text = format!("{constant}\nfn kept() {{}}\n");
        assert_eq!(cfg_test_spans(&text), [(0, constant.len())]);
    }

    #[test]
    fn a_test_module_with_a_comment_and_an_attribute_after_its_cfg_is_test_only() {
        let corpus = Corpus::in_memory([
            (
                "crates/a/src/lib.rs",
                "#[cfg(all(test, feature = \"x\"))]\n// Why the next attribute.\n\
                 #[cfg_attr(not(feature = \"y\"), allow(dead_code))]\nmod world;\nmod other;\n",
            ),
            ("crates/a/src/world.rs", "fn w() {}\n"),
            ("crates/a/src/other.rs", "fn o() {}\n"),
        ]);
        assert_eq!(
            cfg_test_files(&corpus, &["crates/a/src/lib.rs"]),
            BTreeSet::from(["crates/a/src/world.rs".to_string()])
        );
    }

    #[test]
    fn subsystem_spawn_gate_refuses_a_tree_without_the_enum() {
        let corpus = Corpus::in_memory([(SUBSYSTEM_SOURCE, "pub struct X;\n")]);
        assert_eq!(
            declared_subsystems(&corpus).unwrap_err(),
            "subsystem-spawn FAIL: cannot find `pub enum WzRuntime` in crates/wz-runtime-tokio/src/runtime_pool.rs; this gate must not report on a partition it cannot read"
        );
    }

    #[test]
    fn subsystem_spawn_gate_parses_its_flags_as_argparse_does() {
        let argv = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let given = CLI.parse("p", &argv(&["--verb", "--sel"])).expect("parses");
        assert!(given.flag("verbose") && given.flag("selftest"));
        let err = CLI.parse("p", &argv(&["--check"])).expect_err("refused");
        assert_eq!(err.code, 2);
        assert!(err
            .stderr
            .ends_with("p: error: unrecognized arguments: --check\n"));
        let help = CLI.parse("p", &argv(&["-h"])).expect_err("the help");
        assert_eq!(
            (help.code, help.stdout.as_str()),
            (
                0,
                "usage: p [-h] [--verbose] [--selftest]\n\noptions:\n  -h, --help  show this \
                 help message and exit\n  --verbose\n  --selftest\n"
            )
        );
        let explicit = CLI
            .parse("p", &argv(&["--verbose=1"]))
            .expect_err("refused");
        assert!(explicit
            .stderr
            .ends_with("p: error: argument --verbose: ignored explicit argument '1'\n"));
    }
}
