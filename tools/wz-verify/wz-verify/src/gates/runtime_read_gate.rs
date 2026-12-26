// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `runtime-read-gate`: a file of the checkout that a test reads while it runs is named where it
//! is read, by a literal tree path.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh runtime_read_gate`.
//! It has no script: it was written here.
//!
//! # Why
//!
//! A test's compile closure is what rustc read (its dep-info). A file the test opens by path at run
//! time is not in it, so a key of the test made from that closure does not move when the file does,
//! and a run selected by that key passes on a file it never read again. The reads are declared, as
//! Bazel's `data` attribute declares them: `wz_codegen_build::data("<tree path>")` for a file,
//! `data_dir("<tree path>")` for a directory whose listing and files the test reads. The literal is
//! the declaration a key's reader finds in the source (docs/design/test-fixtures.md, "Runtime
//! reads"). A product of the tree is no read of it: it is a fixture, keyed by its recipe.
//!
//! # The rule
//!
//! Every tracked `.rs` file under `crates/` and `deploy/` is read with its comments blanked, except
//! a build script (`build.rs`, whose reads cargo keys by `rerun-if-changed`) and the crate
//! `wz-codegen-build`, which is the door the declarations go through. A finding is:
//!
//! 1. `env!("CARGO_MANIFEST_DIR")` outside an `include!`, `include_str!` or `include_bytes!` (whose
//!    file rustc reads, so dep-info holds it) and outside a `concat!` of string literals and that
//!    variable alone (a literal path the reader resolves from the package);
//! 2. `var("CARGO_MANIFEST_DIR")` or `var_os(..)` of it, a checkout path made at run time;
//! 3. a call of `checkout_root()`, the door's own root;
//! 4. a call of `data` or `data_dir` of `wz_codegen_build` whose argument is not one string
//!    literal, or whose literal is not a path within the tree from its root, or names no file
//!    (`data`) or no directory (`data_dir`) of the tree; a path inside a submodule is held by its
//!    gitlink;
//! 5. `fs::read`, `fs::read_to_string`, `fs::read_dir`, `fs::metadata` or `File::open` of a
//!    relative literal, a read of the test's working directory, which is its package's.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use regex::Regex;
use wz_corpus::{strip, Corpus, Literals};

use crate::gate::{Context, Found, Gate, Moved, Origin, Reads, Report};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5): the
/// sources, and every path of the tree a declaration may name.
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &[],
};

/// What a run of the selftest alone reads: its fixtures are texts in memory.
pub const SELFTEST_READS: Reads = Reads {
    graph: false,
    paths: &[],
    env: &[],
    outside: &[],
};

/// The directories whose Rust sources are read.
const SCOPE: [&str; 2] = ["crates", "deploy"];
/// The crate the declarations go through.
const DOOR: &str = "crates/wz-codegen-build/";
/// The fewest files the population may hold before the gate refuses to grade.
const POPULATION_FLOOR: usize = 400;

/// What a tree path names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    Dir,
    /// At or below a submodule's gitlink: the gitlink holds it.
    Submodule,
    Absent,
}

static MANIFEST_ENV: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"\b(?:option_)?env!\s*\(\s*"CARGO_MANIFEST_DIR"\s*\)"#).expect("a pattern")
});
static MANIFEST_VAR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"\bvar(?:_os)?\s*\(\s*"CARGO_MANIFEST_DIR"\s*\)"#).expect("a pattern")
});
static CHECKOUT_ROOT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\bcheckout_root\s*\(").expect("a pattern"));
static USE_DOOR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\buse\s+wz_codegen_build::([^;]*);").expect("a pattern"));
static DECLARING_CALL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:\bwz_codegen_build\s*::\s*)?\b(data_dir|data)\s*\(").expect("a pattern")
});
static RELATIVE_OPEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"\b(?:fs::(?:read_to_string|read_dir|read|metadata|symlink_metadata)|File::open)\s*\(\s*"[^"/]"#,
    )
    .expect("a pattern")
});
/// A string literal, its body blanked: plain, byte, C or raw.
static LITERAL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r##"^(?:[bc]?r(#*)"[^"]*"#*|[bc]?"[^"]*")$"##).expect("a pattern"));
static MANIFEST_ENV_WHOLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"^env!\s*\(\s*"CARGO_MANIFEST_DIR"\s*\)$"#).expect("a pattern"));

/// One pair of brackets, with the macro it invokes when a `name!` opens it.
struct Pair {
    open: usize,
    close: usize,
    invokes: Option<String>,
}

/// The name of the macro whose `!` precedes the bracket at `at`.
fn invoked_before(text: &str, at: usize) -> Option<String> {
    let before = text[..at].trim_end().strip_suffix('!')?.trim_end();
    let start = before
        .rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .map_or(0, |i| i + 1);
    let name = &before[start..];
    (!name.is_empty()).then(|| name.to_string())
}

/// Every bracket pair of a text whose comments and literal bodies are blanked; one left open
/// closes at the end.
fn pairs(blank: &str) -> Vec<Pair> {
    let mut open: Vec<(usize, Option<String>)> = Vec::new();
    let mut out = Vec::new();
    for (i, c) in blank.bytes().enumerate() {
        match c {
            b'(' | b'[' | b'{' => open.push((i, invoked_before(blank, i))),
            b')' | b']' | b'}' => {
                if let Some((at, invokes)) = open.pop() {
                    out.push(Pair {
                        open: at,
                        close: i,
                        invokes,
                    });
                }
            }
            _ => {}
        }
    }
    out.extend(open.into_iter().map(|(at, invokes)| Pair {
        open: at,
        close: blank.len(),
        invokes,
    }));
    out
}

/// The pairs that hold `start..end`, innermost first.
fn enclosing(pairs: &[Pair], start: usize, end: usize) -> Vec<&Pair> {
    let mut held: Vec<&Pair> = pairs
        .iter()
        .filter(|p| p.open < start && end <= p.close)
        .collect();
    held.sort_by_key(|p| std::cmp::Reverse(p.open));
    held
}

/// The spans of the top-level arguments inside a pair, empty ones left out.
fn arguments(blank: &str, pair: &Pair) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let (mut depth, mut start) = (0usize, pair.open + 1);
    let end = pair.close.min(blank.len());
    let mut push = |s: usize, e: usize| {
        if !blank[s..e].trim().is_empty() {
            out.push((s, e));
        }
    };
    for (i, c) in blank.bytes().enumerate().take(end).skip(pair.open + 1) {
        match c {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth = depth.saturating_sub(1),
            b',' if depth == 0 => {
                push(start, i);
                start = i + 1;
            }
            _ => {}
        }
    }
    push(start, end);
    out
}

fn is_literal(blank: &str, (s, e): (usize, usize)) -> bool {
    LITERAL.is_match(blank[s..e].trim())
}

/// Whether a `concat!` is a literal path: its arguments are string literals and
/// `env!("CARGO_MANIFEST_DIR")`.
fn literal_concat(keep: &str, blank: &str, pair: &Pair) -> bool {
    arguments(blank, pair)
        .into_iter()
        .all(|arg| is_literal(blank, arg) || MANIFEST_ENV_WHOLE.is_match(keep[arg.0..arg.1].trim()))
}

/// The value of the literal whose text is `lit` (trimmed): none when it holds an escape.
fn literal_value(lit: &str) -> Option<&str> {
    let lit = lit.trim_start_matches(['b', 'c']);
    let body = if let Some(raw) = lit.strip_prefix('r') {
        let hashes = raw.len() - raw.trim_start_matches('#').len();
        raw.get(hashes + 1..raw.len() - hashes - 1)?
    } else {
        lit.get(1..lit.len() - 1)?
    };
    (!body.contains('\\')).then_some(body)
}

/// Whether `path` is written from the tree's root and stays in it.
fn tree_path(path: &str) -> bool {
    !path.is_empty() && path.split('/').all(|s| !matches!(s, "" | "." | ".."))
}

/// What one file holds past the rule, and how many declarations it makes.
pub fn findings_in(rel: &str, text: &str, kind_of: &dyn Fn(&str) -> Kind) -> (Vec<String>, usize) {
    let keep = strip(text, Literals::Keep);
    let blank = strip(text, Literals::Blank);
    let code = |at: usize| {
        blank.as_bytes().get(at) == keep.as_bytes().get(at) && blank.as_bytes()[at] != b' '
    };
    let line = |at: usize| keep[..at].matches('\n').count() + 1;
    let pairs = pairs(&blank);
    let mut found = Vec::new();
    let mut declared = 0usize;
    let mut say = |at: usize, what: String| found.push(format!("{rel}:{}: {what}", line(at)));

    for m in MANIFEST_ENV.find_iter(&keep).filter(|m| code(m.start())) {
        let held = enclosing(&pairs, m.start(), m.end());
        let included = held.iter().any(|p| {
            matches!(
                p.invokes.as_deref(),
                Some("include" | "include_str" | "include_bytes")
            )
        });
        let literal = held.first().is_some_and(|p| {
            p.invokes.as_deref() == Some("concat") && literal_concat(&keep, &blank, p)
        });
        if !(included || literal) {
            say(
                m.start(),
                "a checkout path made from CARGO_MANIFEST_DIR at run time".to_string(),
            );
        }
    }
    for m in MANIFEST_VAR.find_iter(&keep).filter(|m| code(m.start())) {
        say(
            m.start(),
            "a checkout path made from the CARGO_MANIFEST_DIR the run is handed".to_string(),
        );
    }
    for m in CHECKOUT_ROOT.find_iter(&keep).filter(|m| code(m.start())) {
        if !keep[..m.start()].trim_end().ends_with("fn") {
            say(
                m.start(),
                "a checkout path made from checkout_root()".to_string(),
            );
        }
    }
    for m in RELATIVE_OPEN.find_iter(&keep).filter(|m| code(m.start())) {
        say(
            m.start(),
            "a read relative to the working directory a test is run in".to_string(),
        );
    }

    let imported: Vec<&str> = USE_DOOR
        .captures_iter(&keep)
        .filter(|c| code(c.get(0).map_or(0, |m| m.start())))
        .flat_map(|c| {
            let names = c.get(1).map_or("", |m| m.as_str());
            let glob = names.trim() == "*" || names.contains("*");
            ["data", "data_dir"].into_iter().filter(move |name| {
                glob || names
                    .split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_'))
                    .any(|word| word == *name)
            })
        })
        .collect();
    for c in DECLARING_CALL.captures_iter(&keep) {
        let (whole, name) = (c.get(0).expect("the match"), c.get(1).expect("the name"));
        if !code(whole.start()) {
            continue;
        }
        let qualified = whole.start() != name.start();
        let before = keep[..whole.start()].trim_end();
        let a_method_or_path = before.ends_with('.') || before.ends_with("::");
        let defined = before.ends_with("fn");
        if !qualified && (a_method_or_path || defined || !imported.contains(&name.as_str())) {
            continue;
        }
        let open = whole.end() - 1;
        let Some(pair) = pairs.iter().find(|p| p.open == open) else {
            continue;
        };
        let args = arguments(&blank, pair);
        let [arg] = args.as_slice() else {
            say(
                whole.start(),
                format!("{}(..) takes one string literal", name.as_str()),
            );
            continue;
        };
        if !is_literal(&blank, *arg) {
            say(
                whole.start(),
                format!(
                    "{}(..) of a value: the declaration is a string literal",
                    name.as_str()
                ),
            );
            continue;
        }
        let Some(path) = literal_value(keep[arg.0..arg.1].trim()) else {
            say(
                whole.start(),
                format!("{}(..) of a literal with an escape", name.as_str()),
            );
            continue;
        };
        if !tree_path(path) {
            say(
                whole.start(),
                format!(
                    "{}({path:?}) is not a path within the tree from its root",
                    name.as_str()
                ),
            );
            continue;
        }
        let want = if name.as_str() == "data" {
            Kind::File
        } else {
            Kind::Dir
        };
        match kind_of(path) {
            Kind::Submodule => declared += 1,
            got if got == want => declared += 1,
            Kind::Absent => say(
                whole.start(),
                format!("{}({path:?}) names nothing the tree holds", name.as_str()),
            ),
            _ => say(
                whole.start(),
                format!(
                    "{}({path:?}) names a {}",
                    name.as_str(),
                    if want == Kind::File {
                        "directory"
                    } else {
                        "file"
                    }
                ),
            ),
        }
    }
    (found, declared)
}

/// Whether the gate reads `path`.
fn in_scope(path: &str) -> bool {
    path.ends_with(".rs") && !path.starts_with(DOOR) && path.rsplit('/').next() != Some("build.rs")
}

/// The gate over `files` (path, text): what it prints and its exit code.
fn run(
    files: &[(String, String)],
    kind_of: &dyn Fn(&str) -> Kind,
    floor: usize,
    report: &mut Report,
) -> u8 {
    if files.len() < floor {
        report.out(format!(
            "runtime-read-gate: FAIL -- {} file(s) read, under the floor of {floor}; a gate that read nothing must not pass",
            files.len()
        ));
        return 1;
    }
    let mut found = Vec::new();
    let mut declared = 0usize;
    for (rel, text) in files {
        let (f, d) = findings_in(rel, text, kind_of);
        found.extend(f);
        declared += d;
    }
    if !found.is_empty() {
        report.out(format!(
            "runtime-read-gate: FAIL -- {} read(s) of the checkout a run makes without declaring them.",
            found.len()
        ));
        for f in &found {
            report.out(format!("  runtime-read-gate: {f}"));
        }
        report.out(
            "  Name the file with wz_codegen_build::data(\"<tree path>\"), a directory with \
             data_dir(\"<tree path>\"); a product of the tree is a fixture (ensure_fixture).",
        );
        return 1;
    }
    report.out(format!(
        "runtime-read-gate: {} file(s) read, {declared} declared read(s); every checkout path a \
         run reads is named by a literal",
        files.len()
    ));
    0
}

/// What each path of `corpus` names.
fn kind_in(corpus: &Corpus) -> impl Fn(&str) -> Kind + '_ {
    let gitlinks = corpus.gitlinks();
    move |path: &str| {
        if gitlinks.keys().any(|g| {
            path == g.as_str()
                || path
                    .strip_prefix(g.as_str())
                    .is_some_and(|r| r.starts_with('/'))
        }) {
            Kind::Submodule
        } else if corpus.file(path).is_some() {
            Kind::File
        } else if !corpus.under(path).is_empty() {
            Kind::Dir
        } else {
            Kind::Absent
        }
    }
}

/// The paths `moved` took out of `corpus`, and the directories it left with no file, each as
/// a declaration names it: a string literal.
fn taken_out(corpus: &Corpus, moved: &Moved) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for path in &moved.paths {
        if corpus.file(path).is_some() {
            continue;
        }
        out.insert(format!("\"{path}\""));
        let mut dir = path.as_str();
        while let Some((above, _)) = dir.rsplit_once('/') {
            if !corpus.under(above).is_empty() {
                break;
            }
            out.insert(format!("\"{above}\""));
            dir = above;
        }
    }
    out
}

/// What the moved sources hold past the rule, and the sources that name what the change took
/// out: a file no source moved with is named by one that did not move.
fn changed(corpus: &Corpus, moved: &Moved) -> Result<Vec<Found>, String> {
    let gone = taken_out(corpus, moved);
    let sources: Vec<_> = SCOPE
        .iter()
        .flat_map(|dir| corpus.rust_sources(dir))
        .filter(|file| in_scope(file.path()))
        .filter(|file| !gone.is_empty() || moved.paths.contains(file.path()))
        .collect();
    let kind_of = kind_in(corpus);
    let read = corpus.par_map(&sources, |file| {
        file.text().map(|text| {
            let own = moved.paths.contains(file.path());
            (own || gone.iter().any(|name| text.contains(name.as_str()))).then_some(text)
        })
    });
    let mut out = Vec::new();
    for (file, text) in sources.iter().zip(read) {
        let rel = file.path();
        if let Some(text) = text.map_err(|e| format!("{rel}: {e}"))? {
            out.extend(findings_in(rel, text, &kind_of).0);
        }
    }
    Ok(out.into_iter().map(Found::at_line).collect())
}

fn check(cx: &Context) -> Report {
    let corpus = match cx.corpus() {
        Ok(corpus) => corpus,
        Err(e) => return Report::refused(format!("runtime-read-gate: {e}")),
    };
    let sources: Vec<_> = SCOPE
        .iter()
        .flat_map(|dir| corpus.rust_sources(dir))
        .filter(|file| in_scope(file.path()))
        .collect();
    let texts = corpus.par_map(&sources, |file| {
        file.text()
            .map(|text| (file.path().to_string(), text.to_string()))
    });
    let mut files = Vec::with_capacity(texts.len());
    for text in texts {
        match text {
            Ok(one) => files.push(one),
            Err(e) => return Report::refused(format!("runtime-read-gate: {e}")),
        }
    }
    let kind_of = kind_in(corpus);
    let mut report = Report::default();
    let code = run(&files, &kind_of, POPULATION_FLOOR, &mut report);
    report.code = code;
    report
}

/// Each spelling a run makes without declaring it, one a case.
const BAD: &[(&str, &str)] = &[
    (
        "manifest-join",
        r#"fn f() { let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/a.md"); }"#,
    ),
    (
        "manifest-optional",
        r#"fn f() { let p = option_env!("CARGO_MANIFEST_DIR"); }"#,
    ),
    (
        "manifest-concat-of-a-value",
        r#"const P: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/", NAME);"#,
    ),
    (
        "manifest-var",
        r#"fn f() { let p = std::env::var("CARGO_MANIFEST_DIR").unwrap(); }"#,
    ),
    (
        "manifest-var-os",
        r#"fn f() { let p = std::env::var_os("CARGO_MANIFEST_DIR"); }"#,
    ),
    (
        "checkout-root",
        r#"fn f() { let p = wz_codegen_build::checkout_root().join("docs"); }"#,
    ),
    (
        "data-of-a-value",
        r#"use wz_codegen_build::data; fn f(x: &'static str) { let p = data(x); }"#,
    ),
    (
        "data-of-a-concat",
        r#"use wz_codegen_build::{data, data_dir}; fn f() { let d = data_dir(concat!("do", "cs")); }"#,
    ),
    (
        "data-absent",
        r#"fn f() { let p = wz_codegen_build::data("docs/b.md"); }"#,
    ),
    (
        "data-of-a-directory",
        r#"fn f() { let p = wz_codegen_build::data("docs"); }"#,
    ),
    (
        "data-dir-of-a-file",
        r#"fn f() { let p = wz_codegen_build::data_dir("docs/a.md"); }"#,
    ),
    (
        "data-leaving-the-root",
        r#"fn f() { let p = wz_codegen_build::data("../docs/a.md"); }"#,
    ),
    (
        "data-absolute",
        r#"fn f() { let p = wz_codegen_build::data("/docs/a.md"); }"#,
    ),
    (
        "data-escaped",
        r#"fn f() { let p = wz_codegen_build::data("docs/\x61.md"); }"#,
    ),
    (
        "relative-open",
        r#"fn f() { let t = std::fs::read_to_string("tests/x.txt"); }"#,
    ),
    (
        "relative-file-open",
        r#"fn f() { let t = File::open("../x.txt"); }"#,
    ),
];

/// Each spelling that reads nothing undeclared.
const GOOD: &[(&str, &str)] = &[
    (
        "include-str",
        r#"const T: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/a.md"));"#,
    ),
    (
        "include-of-a-value",
        r#"macro_rules! m { ($f:literal) => { include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../out/", $f)); }; }"#,
    ),
    (
        "literal-concat",
        r#"const L: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../wz/link.ld");"#,
    ),
    (
        "declared",
        r#"use wz_codegen_build::{data, data_dir}; fn f() { let a = data("docs/a.md"); let d = data_dir("docs"); let s = data_dir("vendor/sub/include"); let r = data(r"docs/a.md"); }"#,
    ),
    (
        "qualified",
        r#"fn f() { let a = wz_codegen_build::data("docs/a.md"); }"#,
    ),
    (
        "comment",
        "// Path::new(env!(\"CARGO_MANIFEST_DIR\")) and checkout_root()\nfn f() {}",
    ),
    (
        "in-a-literal",
        r##"fn f() { let s = r#"env!("CARGO_MANIFEST_DIR") checkout_root()"#; }"##,
    ),
    (
        "another-data",
        r#"fn data(x: u8) {} fn f(s: &S) { let v = s.data(3); let w = data(4); let y = other::data(5); }"#,
    ),
    (
        "absolute-open",
        r#"fn f() { let t = std::fs::read_to_string("/proc/self/status"); }"#,
    ),
];

fn fixture_kind(path: &str) -> Kind {
    match path {
        "docs/a.md" => Kind::File,
        "docs" => Kind::Dir,
        p if p == "vendor/sub" || p.starts_with("vendor/sub/") => Kind::Submodule,
        _ => Kind::Absent,
    }
}

fn selftest() -> Report {
    let mut report = Report::default();
    let mut failures = 0usize;
    let mut expect = |report: &mut Report, ok: bool, what: String| {
        if !ok {
            failures += 1;
            report.out(format!("runtime-read-gate selftest: FAIL -- {what}"));
        }
    };
    for (name, text) in BAD {
        let (found, _) = findings_in(name, text, &fixture_kind);
        expect(
            &mut report,
            found.len() == 1,
            format!("{name}: {found:?}, not one finding"),
        );
    }
    for (name, text) in GOOD {
        let (found, _) = findings_in(name, text, &fixture_kind);
        expect(
            &mut report,
            found.is_empty(),
            format!("{name} was caught: {found:?}"),
        );
    }
    let good: Vec<(String, String)> = GOOD
        .iter()
        .map(|(n, t)| (n.to_string(), t.to_string()))
        .collect();
    let mut bad = good.clone();
    bad.push((BAD[0].0.to_string(), BAD[0].1.to_string()));
    struct Case<'a> {
        files: &'a [(String, String)],
        floor: usize,
        want: u8,
        wrong: &'static str,
    }
    let cases = [
        Case {
            files: &good,
            floor: good.len() + 1,
            want: 1,
            wrong: "a population under the floor passed",
        },
        Case {
            files: &bad,
            floor: 1,
            want: 1,
            wrong: "a read without a declaration passed",
        },
        Case {
            files: &good,
            floor: 1,
            want: 0,
            wrong: "a declared population failed",
        },
    ];
    for case in cases {
        let mut quiet = Report::default();
        let code = run(case.files, &fixture_kind, case.floor, &mut quiet);
        expect(&mut report, code == case.want, case.wrong.to_string());
    }
    if failures > 0 {
        report.code = 1;
        return report;
    }
    report.out("runtime-read-gate selftest: ok");
    report
}

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &RuntimeReadGate;

/// The gate.
pub struct RuntimeReadGate;

impl Gate for RuntimeReadGate {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify runtime_read_gate")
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
        check(cx)
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match argv {
            [one] if one == "--selftest" => selftest(),
            [] => check(cx),
            _ => {
                let mut report = Report::default();
                report.err("usage: wz-verify runtime_read_gate [--selftest]");
                report.code = 2;
                report
            }
        }
    }

    fn change(&self, tree: &Corpus, moved: &Moved) -> Option<Result<Vec<Found>, String>> {
        let read = |path: &String| {
            in_scope(path) && SCOPE.iter().any(|dir| path.starts_with(&format!("{dir}/")))
        };
        let asked = moved
            .paths
            .iter()
            .any(|path| read(path) || tree.file(path).is_none());
        asked.then(|| changed(tree, moved))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_read_gate_is_wired_under_its_own_name() {
        assert!(GATE.wired());
        assert_eq!(GATE.name(), "runtime_read_gate");
    }

    #[test]
    fn runtime_read_gate_selftest_passes() {
        let report = selftest();
        assert_eq!(report.code, 0, "{}", report.stdout);
        assert!(report.stdout.ends_with("runtime-read-gate selftest: ok\n"));
    }

    #[test]
    fn runtime_read_gate_catches_each_undeclared_read_once_and_spares_each_declared_one() {
        for (name, text) in BAD {
            let (found, _) = findings_in(name, text, &fixture_kind);
            assert_eq!(found.len(), 1, "{name}: {found:?}");
            assert!(found[0].starts_with(&format!("{name}:1: ")), "{found:?}");
        }
        for (name, text) in GOOD {
            assert_eq!(
                findings_in(name, text, &fixture_kind).0,
                Vec::<String>::new(),
                "{name}"
            );
        }
    }

    #[test]
    fn runtime_read_gate_counts_the_declarations_it_holds() {
        let (found, declared) = findings_in("declared", GOOD[3].1, &fixture_kind);
        assert!(found.is_empty(), "{found:?}");
        assert_eq!(declared, 4);
    }

    #[test]
    fn runtime_read_gate_reads_neither_build_scripts_nor_the_door() {
        assert!(in_scope("crates/wz-capture/src/lib.rs"));
        assert!(in_scope("deploy/probe/src/main.rs"));
        assert!(!in_scope("crates/wz-capture/build.rs"));
        assert!(!in_scope("crates/wz-codegen-build/src/data.rs"));
        assert!(!in_scope("crates/wz-capture/Cargo.toml"));
    }

    #[test]
    fn runtime_read_gate_fails_a_population_under_its_floor() {
        let mut report = Report::default();
        assert_eq!(run(&[], &fixture_kind, 1, &mut report), 1);
        assert!(
            report.stdout.contains("under the floor of 1"),
            "{}",
            report.stdout
        );
    }

    #[test]
    fn runtime_read_gate_takes_no_argument_but_the_selftest() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let report = RuntimeReadGate.main(&cx, &["--check".to_string()]);
        assert_eq!(report.code, 2);
        assert_eq!(
            report.stderr,
            "usage: wz-verify runtime_read_gate [--selftest]\n"
        );
    }

    #[test]
    fn runtime_read_gate_answers_a_change_for_the_sources_it_moves_and_the_paths_it_takes_out() {
        let bad = r#"fn f() { let p = std::env::var("CARGO_MANIFEST_DIR"); }"#;
        let names = r#"fn f() { wz_codegen_build::data("docs/a.md"); wz_codegen_build::data_dir("docs/d"); }"#;
        let tree = Corpus::in_memory([
            ("crates/a/src/lib.rs", bad),
            ("crates/b/src/lib.rs", bad),
            ("crates/c/src/lib.rs", names),
            ("docs/b.md", ""),
        ]);
        let said = |paths: &[&str]| -> Vec<String> {
            GATE.change(&tree, &Moved::of(paths))
                .unwrap()
                .unwrap()
                .into_iter()
                .map(|found| found.key)
                .collect()
        };
        // Red if a source that did not move is answered for.
        assert_eq!(
            said(&["crates/a/src/lib.rs"]),
            ["crates/a/src/lib.rs: a checkout path made from the CARGO_MANIFEST_DIR the run is handed"]
        );
        // Red if a declaration of a source that did not move, of a file the change took out or of
        // a directory it left empty, is not asked again.
        assert_eq!(said(&["docs/a.md"]).len(), 2);
        assert_eq!(said(&["docs/d/one.txt"]).len(), 2);
        assert_eq!(said(&["docs/other.md"]), [""; 0]);
        assert!(GATE.change(&tree, &Moved::of(&["docs/b.md"])).is_none());
    }
}
