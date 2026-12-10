// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `router-interest-qos`: every Interest a router-plane file emits goes through a builder that
//! stamps `ext_qos`, and the router-plane builder is used by the router plane only.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! router_interest_qos_gate`. It is the port of the script of the same name, whose output it gave
//! byte for byte; that script is deleted, and the rule is this file's. `scripts/run-ci.sh` and the
//! hook run it with no argument.
//!
//! # The rule
//!
//! Each plane reaches for its own `Interest` builder. Upstream's routing hats stamp `ext_qos` on
//! every Interest they propagate while its api plane stamps it on one site of seven, so a
//! router-plane emit served by an api-plane builder goes out bare. The stamping and bare builders
//! are read from `interest_build.rs` by whether each `pub fn build_interest_*` calls
//! `set_interest_qos`, itself or through another builder of the file it wraps; a file is
//! router-plane when its production region speaks in the router's `FaceId` (a crate that declares its own `FaceId` names something else by it); and the call sites
//! are every production `build_interest_<name>(` under `crates/`. Every router-plane call must name
//! a stamping builder. `ROUTER_PLANE_BUILDER` is the one declared name, judged from four sides: it
//! exists, it stamps, a router-plane site calls it, and no api-plane site does. A router-plane
//! `InterestOwned { .. }` in production bypasses every builder and is held by a ratchet at zero.
//! Each population must be non-empty.
//!
//! # Differences from the script
//!
//! 1. The population is what the corpus lists under `crates/` (README, case 12); Python reads
//!    `git ls-files 'crates/**/*.rs' 'crates/*.rs'`, tracked only. The selftest's fixture trees
//!    are corpora in memory where Python commits them to scratch repositories.
//! 2. The selftest derives the population of `findings`' failure branches from this file's own
//!    source (each `out.push(` in `fn findings`, its first literal chunk of twelve characters or
//!    more, cut at forty), where Python reads its own syntax tree. The messages are the same, so
//!    the fragments and their count are.
//! 3. Any argument but `--selftest` is ignored, as Python's `"--selftest" in sys.argv` ignores it;
//!    there is no usage error.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::text::{py_str, py_str_list};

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

const BUILDER_FILE: &str = "crates/wz-session-core/src/interest_build.rs";
const ROUTER_PLANE_BUILDER: &str = "build_interest_propagated";
const ROUTER_FACE_ID_FILE: &str = "crates/wz-router-core/src/face.rs";

static BUILDER_DEF: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^pub fn (build_interest_\w+)\s*\(", pyre::NONE));
static STAMP_CALL: LazyLock<Re> = LazyLock::new(|| Re::new(r"\bset_interest_qos\s*\(", pyre::NONE));
static BUILDER_CALL: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\b(build_interest_\w+)\s*\(", pyre::NONE));
static FACE_ID: LazyLock<Re> = LazyLock::new(|| Re::new(r"\bFaceId\b", pyre::NONE));
static FACE_ID_DEF: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:struct|enum|type)\s+FaceId\b",
        pyre::NONE,
    )
});
static DIRECT_BUILD: LazyLock<Re> = LazyLock::new(|| Re::new(r"\bInterestOwned\s*\{", pyre::NONE));
static MODULE_OPEN: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*\{", pyre::NONE));
static ATTR_OPEN: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\s*#\[", pyre::NONE));
static MODULE_END: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\}", pyre::NONE));

/// Every Rust file under `crates/` the corpus lists, in git's order.
fn tracked_rust(corpus: &Corpus) -> Vec<String> {
    corpus
        .entries()
        .iter()
        .filter(|(path, entry)| {
            entry.is_blob() && path.starts_with("crates/") && path.ends_with(".rs")
        })
        .map(|(path, _)| path.clone())
        .collect()
}

/// `(repo / rel).read_text(encoding="utf-8")`, None where it raises.
fn read_text(corpus: &Corpus, rel: &str) -> Option<String> {
    let file = corpus.file(rel)?;
    let text = std::str::from_utf8(file.bytes().ok()?).ok()?;
    Some(py::universal_newlines(text))
}

/// The path's directory components and its name.
fn parts(rel: &str) -> Vec<&str> {
    rel.split('/')
        .filter(|p| !p.is_empty() && *p != ".")
        .collect()
}

/// `Path.stem` of a file name.
fn stem(name: &str) -> &str {
    match name.rfind('.') {
        Some(at) if at > 0 && at + 1 < name.len() => &name[..at],
        _ => name,
    }
}

/// The 1-based lines inside a test module.
fn test_lines(rel: &str, lines: &[&str]) -> BTreeSet<usize> {
    let p = parts(rel);
    let (dirs, name) = p.split_at(p.len().saturating_sub(1));
    if name.first() == Some(&"tests.rs") || dirs.contains(&"tests") {
        return (1..=lines.len()).collect();
    }
    let mut inside = BTreeSet::new();
    let mut open = false;
    let mut attr_buf = String::new();
    let mut pending = String::new();
    for (i, line) in lines.iter().enumerate() {
        let i = i + 1;
        if open {
            inside.insert(i);
            if MODULE_END.match_(line).is_some() {
                open = false;
            }
            continue;
        }
        if !attr_buf.is_empty() || ATTR_OPEN.match_(line).is_some() {
            attr_buf.push_str(line);
            if attr_buf.matches('[').count() <= attr_buf.matches(']').count() {
                pending.push_str(&attr_buf);
                attr_buf.clear();
            }
            continue;
        }
        let stripped = py::strip(line);
        if stripped.is_empty() || stripped.starts_with("//") {
            continue;
        }
        if let Some(m) = MODULE_OPEN.match_(line) {
            if m.g(1).contains("test") || pending.contains("test") {
                open = true;
                inside.insert(i);
            }
        }
        pending.clear();
    }
    inside
}

/// `Path(parent).with_suffix(".rs")`.
fn with_rs_suffix(parent: &str) -> String {
    let (dir, name) = match parent.rsplit_once('/') {
        Some((dir, name)) => (format!("{dir}/"), name),
        None => (String::new(), parent),
    };
    format!("{dir}{}.rs", stem(name))
}

/// Whether the file that declares `rel` gates it behind `test`.
fn declared_as_test_module(corpus: &Corpus, rel: &str) -> bool {
    let p = parts(rel);
    let Some(name) = p.last() else {
        return false;
    };
    let file_stem = stem(name);
    if matches!(file_stem, "mod" | "lib" | "main") {
        return false;
    }
    let decl = Re::new(
        &format!(
            r"^\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+{}\s*;",
            pyre::escape(file_stem)
        ),
        pyre::NONE,
    );
    let parent = p[..p.len() - 1].join("/");
    let parent = if parent.is_empty() {
        ".".to_string()
    } else {
        parent
    };
    for candidate in [with_rs_suffix(&parent), format!("{parent}/mod.rs")] {
        let Some(text) = read_text(corpus, &candidate) else {
            continue;
        };
        let mut attr_buf = String::new();
        let mut pending = String::new();
        for line in py::splitlines(&text) {
            if !attr_buf.is_empty() || ATTR_OPEN.match_(line).is_some() {
                attr_buf.push_str(line);
                if attr_buf.matches('[').count() <= attr_buf.matches(']').count() {
                    pending.push_str(&attr_buf);
                    attr_buf.clear();
                }
                continue;
            }
            let stripped = py::strip(line);
            if stripped.is_empty() || stripped.starts_with("//") {
                continue;
            }
            if decl.match_(line).is_some() {
                return pending.contains("test");
            }
            pending.clear();
        }
    }
    false
}

fn is_comment(line: &str) -> bool {
    let stripped = py::lstrip(line);
    stripped.starts_with("//") || stripped.starts_with('*')
}

/// (stamping, bare): read out of the builder file's own bodies. A builder stamps when its body
/// calls `set_interest_qos`, or calls another builder of the file that stamps: a builder that
/// wraps another hands on the Interest the other built.
fn classify_builders(text: &str) -> (BTreeSet<String>, BTreeSet<String>) {
    let lines = py::splitlines(text);
    let in_test = test_lines(BUILDER_FILE, &lines);
    let stop = in_test.iter().next().map_or(lines.len(), |first| first - 1);
    let starts: Vec<(usize, String)> = lines[..stop.min(lines.len())]
        .iter()
        .enumerate()
        .filter_map(|(i, line)| {
            BUILDER_DEF
                .match_(line)
                .map(|m| (i + 1, m.g(1).to_string()))
        })
        .collect();
    let bodies: Vec<(&str, String)> = starts
        .iter()
        .enumerate()
        .map(|(idx, (line_no, name))| {
            let end = starts.get(idx + 1).map_or(stop, |next| next.0 - 1);
            let body: Vec<&str> = lines[line_no - 1..end.max(line_no - 1)]
                .iter()
                .copied()
                .filter(|line| !is_comment(line))
                .collect();
            (name.as_str(), body.join("\n"))
        })
        .collect();
    let mut stamping: BTreeSet<String> = bodies
        .iter()
        .filter(|(_, body)| STAMP_CALL.search(body).is_some())
        .map(|(name, _)| (*name).to_string())
        .collect();
    loop {
        let wrapping: Vec<String> = bodies
            .iter()
            .filter(|(name, body)| {
                !stamping.contains(*name)
                    && BUILDER_CALL
                        .finditer(body)
                        .iter()
                        .any(|call| call.g(1) != *name && stamping.contains(call.g(1)))
            })
            .map(|(name, _)| (*name).to_string())
            .collect();
        if wrapping.is_empty() {
            break;
        }
        stamping.extend(wrapping);
    }
    let bare = bodies
        .iter()
        .map(|(name, _)| (*name).to_string())
        .filter(|name| !stamping.contains(name))
        .collect();
    (stamping, bare)
}

/// Whether a file's production region speaks in `FaceId`.
fn is_router_plane(lines: &[&str], in_test: &BTreeSet<usize>) -> bool {
    lines.iter().enumerate().any(|(i, line)| {
        !in_test.contains(&(i + 1)) && !is_comment(line) && FACE_ID.search(line).is_some()
    })
}

fn crate_of(rel: &str) -> String {
    parts(rel).into_iter().take(2).collect::<Vec<_>>().join("/")
}

/// Whether the router's `FaceId` is declared where `ROUTER_FACE_ID_FILE` says, and the crates
/// that declare a `FaceId` of their own.
fn face_id_definitions(corpus: &Corpus) -> (bool, BTreeSet<String>) {
    let mut router_defined = false;
    let mut own = BTreeSet::new();
    for rel in tracked_rust(corpus) {
        let Some(text) = read_text(corpus, &rel) else {
            continue;
        };
        if !text.contains("FaceId") || declared_as_test_module(corpus, &rel) {
            continue;
        }
        let lines = py::splitlines(&text);
        let in_test = test_lines(&rel, &lines);
        for (n, line) in lines.iter().enumerate() {
            if in_test.contains(&(n + 1)) || is_comment(line) || FACE_ID_DEF.match_(line).is_none()
            {
                continue;
            }
            if rel == ROUTER_FACE_ID_FILE {
                router_defined = true;
            } else {
                own.insert(crate_of(&rel));
            }
        }
    }
    own.remove(&crate_of(ROUTER_FACE_ID_FILE));
    (router_defined, own)
}

/// A production builder call: file, line, builder, whether the file is router-plane.
type CallSite = (String, usize, String, bool);

/// Every production builder call outside the builder file, and the router-plane files that
/// construct an `InterestOwned` literal in production.
fn call_sites(corpus: &Corpus, own_face_crates: &BTreeSet<String>) -> (Vec<CallSite>, Vec<String>) {
    let mut sites = Vec::new();
    let mut direct = Vec::new();
    for rel in tracked_rust(corpus) {
        if rel == BUILDER_FILE {
            continue;
        }
        let Some(text) = read_text(corpus, &rel) else {
            continue;
        };
        if !text.contains("build_interest_") && !text.contains("InterestOwned") {
            continue;
        }
        if declared_as_test_module(corpus, &rel) {
            continue;
        }
        let lines = py::splitlines(&text);
        let in_test = test_lines(&rel, &lines);
        let router =
            is_router_plane(&lines, &in_test) && !own_face_crates.contains(&crate_of(&rel));
        for (i, line) in lines.iter().enumerate() {
            let n = i + 1;
            if in_test.contains(&n) || is_comment(line) {
                continue;
            }
            for m in BUILDER_CALL.finditer(line) {
                sites.push((rel.clone(), n, m.g(1).to_string(), router));
            }
            if router && DIRECT_BUILD.search(line).is_some() {
                direct.push(format!("{rel}:{n}"));
            }
        }
    }
    (sites, direct)
}

/// What the gate prints when it passes.
#[derive(Debug, Default, Clone, Copy)]
struct Counts {
    stamping: usize,
    bare: usize,
    router_calls: usize,
    api_calls: usize,
}

/// Every problem this gate can report, and the counts it prints (none when the builder file
/// is not there).
fn findings(corpus: &Corpus) -> (Vec<String>, Option<Counts>) {
    let mut out: Vec<String> = Vec::new();
    let Some(builder_text) = corpus
        .file(BUILDER_FILE)
        .and_then(|_| read_text(corpus, BUILDER_FILE))
    else {
        out.push(format!(
            "{BUILDER_FILE} does not exist; the builders have moved"
        ));
        return (out, None);
    };
    let (stamping, bare) = classify_builders(&builder_text);
    if stamping.is_empty() {
        out.push(format!(
            "NO builder in {BUILDER_FILE} calls `set_interest_qos`. Either the stamp was renamed or \
             the api-plane ext_qos R311y801 paid for is gone; either way every router-plane check \
             below has nothing to require."
        ));
    }
    if bare.is_empty() {
        out.push(format!(
            "EVERY builder in {BUILDER_FILE} stamps `ext_qos`. Upstream leaves it at DEFAULT on six \
             of its seven api-level Interests \
             (`zenoh/src/api/session.rs` @ `ext_qos: interest::ext::QoSType::DEFAULT`), so a \
             uniform wz is a wz that \
             diverges -- the stamp has been applied a layer too low."
        ));
    }
    let (router_defined, own) = face_id_definitions(corpus);
    if !router_defined {
        out.push(format!(
            "the router's `FaceId` is not declared in {ROUTER_FACE_ID_FILE}, so which `FaceId` \
             makes a file router-plane is unknown, and a crate declaring its own would be read as \
             the router's. Point ROUTER_FACE_ID_FILE at where it moved."
        ));
    }
    let (sites, direct) = call_sites(corpus, &own);
    let router_sites: Vec<&CallSite> = sites.iter().filter(|s| s.3).collect();
    let api_sites: Vec<&CallSite> = sites.iter().filter(|s| !s.3).collect();
    if sites.is_empty() {
        out.push(
            "NO production `build_interest_*` call anywhere under crates/. The population is \
             empty, so every check passed by having nothing to look at -- the builders have been \
             renamed or the callers have gone."
                .to_string(),
        );
    }
    if router_sites.is_empty() {
        out.push(
            "NO production `build_interest_*` call in a router-plane file (one whose production \
             region speaks in `FaceId`). This gate's whole subject is that set; empty, it cannot \
             fail."
                .to_string(),
        );
    }
    if api_sites.is_empty() {
        out.push(
            "NO production `build_interest_*` call in an api-plane file. The two planes are what \
             this gate distinguishes, and one of them has vanished -- the `FaceId` discriminator \
             has stopped discriminating."
                .to_string(),
        );
    }
    for (key, line, name, _) in &router_sites {
        if bare.contains(name) {
            out.push(format!(
                "{key}:{line} propagates through `{name}`, which does not stamp `ext_qos`. Every \
                 one of upstream's six routing-hat propagation sites writes `QoSType::INTEREST` -- \
                 three in the client hat's `interests.rs` and three in the peer hat's -- with no \
                 Current/CurrentFuture split. Call `{ROUTER_PLANE_BUILDER}`."
            ));
        } else if !stamping.contains(name) {
            out.push(format!(
                "{key}:{line} calls `{name}`, which {BUILDER_FILE} does not define as a public \
                 builder. A router-plane emit through an unclassified builder is one this gate \
                 cannot judge."
            ));
        }
    }
    if !stamping.contains(ROUTER_PLANE_BUILDER) && !bare.contains(ROUTER_PLANE_BUILDER) {
        out.push(format!(
            "the declared router-plane builder `{ROUTER_PLANE_BUILDER}` is not defined in \
             {BUILDER_FILE}; the baseline is stale"
        ));
    } else {
        if !stamping.contains(ROUTER_PLANE_BUILDER) {
            out.push(format!(
                "`{ROUTER_PLANE_BUILDER}` is declared as the router-plane builder and does not \
                 call `set_interest_qos`. That is the one thing the plane requires of it."
            ));
        }
        if !router_sites.iter().any(|s| s.2 == ROUTER_PLANE_BUILDER) {
            out.push(format!(
                "no router-plane file calls `{ROUTER_PLANE_BUILDER}`. A builder the router never \
                 reaches is a fix that has been routed around."
            ));
        }
        for (key, line, name, _) in &api_sites {
            if name == ROUTER_PLANE_BUILDER {
                out.push(format!(
                    "{key}:{line} calls `{ROUTER_PLANE_BUILDER}` from an api-plane file. \
                     Upstream's api plane leaves `ext_qos` at DEFAULT on six of seven sites \
                     (`zenoh/src/api/session.rs` @ `ext_qos: interest::ext::QoSType::DEFAULT`); \
                     stamping here makes wz uniform where upstream is not."
                ));
            }
        }
    }
    for at in &direct {
        out.push(format!(
            "{at} builds an `InterestOwned` literal in a router-plane file's production code. A \
             direct construction reaches the wire without any builder, so no plane rule applies to \
             it -- route it through `{ROUTER_PLANE_BUILDER}`."
        ));
    }
    let counts = Counts {
        stamping: stamping.len(),
        bare: bare.len(),
        router_calls: router_sites.len(),
        api_calls: api_sites.len(),
    };
    (out, Some(counts))
}

fn check(cx: &Context) -> Report {
    let corpus = match cx.corpus() {
        Ok(corpus) => corpus,
        Err(e) => return Report::refused(format!("  router-interest-qos FAIL: {e}")),
    };
    let (problems, counts) = findings(corpus);
    let mut report = Report::default();
    if !problems.is_empty() {
        report.err("  router-interest-qos FAIL:");
        for line in problems {
            report.err(format!("    - {line}"));
        }
        report.code = 1;
        return report;
    }
    let c = counts.unwrap_or_default();
    report.out(format!(
        "  router-interest-qos: {} router-plane call(s) all through a stamping builder ({} \
         stamping / {} bare; {} api-plane call(s) left alone)",
        c.router_calls, c.stamping, c.bare, c.api_calls
    ));
    report
}

// ---------------------------------------------------------------------------------------------
// The selftest.

/// (label, file, body, whether a router-plane bare call must be reported).
const CASES: &[(&str, &str, &str, bool)] = &[
    (
        "the defect",
        "crates/x/src/y_forward.rs",
        "fn p(&self, f: FaceId) {\n    let b = build_interest_liveliness_get(1, 0, Some(t));\n}\n",
        true,
    ),
    (
        "the fix",
        "crates/x/src/y_forward.rs",
        "fn p(&self, f: FaceId) {\n    let b = build_interest_propagated(1, cf, 0, Some(t));\n}\n",
        false,
    ),
    (
        "api plane may go bare",
        "crates/x/src/session/mod.rs",
        "fn declare(&self) {\n    let b = build_interest_liveliness_get(1, 0, Some(t));\n}\n",
        false,
    ),
    (
        "test module is exempt",
        "crates/x/src/y_forward.rs",
        "fn p(&self, f: FaceId) {}\n#[cfg(test)]\nmod tests {\n    fn t() { build_interest_liveliness_get(1, 0, None); }\n}\n",
        false,
    ),
    (
        "multi-line-gated test module is exempt",
        "crates/x/src/y_forward.rs",
        "fn p(&self, f: FaceId) {}\n#[cfg(all(\n  test,\n  feature = \"q\",\n))]\nmod tests {\n    fn t() { build_interest_liveliness_get(1, 0, None); }\n}\n",
        false,
    ),
    (
        "a comment is not a call",
        "crates/x/src/y_forward.rs",
        "fn p(&self, f: FaceId) {}\n// use build_interest_liveliness_get here\n",
        false,
    ),
    (
        "FaceId in a test does not reclassify",
        "crates/x/src/session/mod.rs",
        "fn declare(&self) { build_interest_liveliness_get(1, 0, None); }\n#[cfg(test)]\nmod tests {\n    fn t() { let f = FaceId(0); }\n}\n",
        false,
    ),
    (
        "production resumes after a test module",
        "crates/x/src/y_forward.rs",
        "fn q(&self, f: FaceId) {}\n#[cfg(test)]\nmod tests {\n    fn t() {}\n}\nfn p(&self) { build_interest_liveliness_get(1, 0, None); }\n",
        true,
    ),
    (
        "a test module named something else is still a test module",
        "crates/x/src/y_forward.rs",
        "fn p(&self, f: FaceId) {}\n#[cfg(test)]\nmod interest_tests {\n    fn t() { build_interest_liveliness_get(1, 0, None); }\n}\n",
        false,
    ),
    (
        "cfg(test) reaches a module across a doc comment",
        "crates/x/src/y_forward.rs",
        "fn p(&self, f: FaceId) {}\n#[cfg(all(\n  test,\n  feature = \"q\",\n))]\n/// The interest arm's own tests.\nmod wire_vectors {\n    fn t() { build_interest_liveliness_get(1, 0, None); }\n}\n",
        false,
    ),
    (
        "an ordinary gated module stays production",
        "crates/x/src/y_forward.rs",
        "fn p(&self, f: FaceId) {}\n#[cfg(feature = \"routing-peer\")]\nmod broker {\n    fn t() { build_interest_liveliness_get(1, 0, None); }\n}\n",
        true,
    ),
    (
        "a cfg(test) fn does not make the next module a test module",
        "crates/x/src/y_forward.rs",
        "fn p(&self, f: FaceId) {}\n#[cfg(test)]\nfn helper() {}\nmod broker {\n    fn t() { build_interest_liveliness_get(1, 0, None); }\n}\n",
        true,
    ),
];

const STAMPING_BUILDER: &str = "/// Stamps via `set_interest_qos(..)`.\npub fn build_interest_propagated(\n) -> R {\n    let mut i = inner()?;\n    set_interest_qos(&mut i, QOS_DECLARE);\n    Ok(i)\n}\n";
const BARE_BUILDER: &str = "pub fn build_interest_bare(\n) -> R {\n    inner()\n}\n";
const ROUTER_CALL: &str = "fn p(&self, f: FaceId) {\n    let _ = build_interest_propagated();\n}\n";
const API_CALL: &str = "fn q(&self) {\n    let _ = build_interest_bare();\n}\n";
const BARE_CALL: &str = "fn p(&self, f: FaceId) {\n    let _ = build_interest_bare();\n}\n";

fn both_builders() -> String {
    format!("{STAMPING_BUILDER}\n{BARE_BUILDER}")
}

/// Whether a case's body reports a router-plane bare call.
fn case_reports(rel: &str, body: &str) -> bool {
    let lines = py::splitlines(body);
    let in_test = test_lines(rel, &lines);
    let router = is_router_plane(&lines, &in_test);
    lines.iter().enumerate().any(|(i, line)| {
        !in_test.contains(&(i + 1))
            && !is_comment(line)
            && router
            && BUILDER_CALL
                .finditer(line)
                .iter()
                .any(|m| m.g(1) == "build_interest_liveliness_get")
    })
}

fn predicate_failures() -> Vec<String> {
    let mut failures = Vec::new();
    for (label, rel, body, want) in CASES {
        let got = case_reports(rel, body);
        if got != *want {
            failures.push(format!(
                "{label}: reported={}, want {}",
                py_bool(got),
                py_bool(*want)
            ));
        }
    }
    let fixture = "pub fn build_interest_a(\n) -> R {\n    inner()\n}\n\n/// Stamps via `set_interest_qos(..)` because the router plane says so.\npub fn build_interest_b(\n) -> R {\n    let mut i = inner()?;\n    set_interest_qos(&mut i, QOS_DECLARE);\n    Ok(i)\n}\n\npub fn build_interest_d(\n) -> R {\n    build_interest_b()\n}\n\npub fn build_interest_e(\n) -> R {\n    build_interest_a()\n}\n\n#[cfg(test)]\nmod tests {\n    pub fn build_interest_c() { set_interest_qos(x); }\n}\n";
    let (stamping, bare) = classify_builders(fixture);
    let sorted = |set: &BTreeSet<String>| py_str_list(&set.iter().collect::<Vec<_>>());
    let want = |names: [&str; 2]| {
        names
            .map(str::to_string)
            .into_iter()
            .collect::<BTreeSet<_>>()
    };
    if stamping != want(["build_interest_b", "build_interest_d"]) {
        failures.push(format!(
            "classify_builders stamping = {}, want [build_interest_b, build_interest_d]",
            sorted(&stamping)
        ));
    }
    if bare != want(["build_interest_a", "build_interest_e"]) {
        failures.push(format!(
            "classify_builders bare = {}, want [build_interest_a, build_interest_e]",
            sorted(&bare)
        ));
    }
    let direct_body = "fn p(&self, f: FaceId) {\n    let i = InterestOwned {\n    };\n}\n";
    let lines = py::splitlines(direct_body);
    let in_test = test_lines("crates/x/src/y_forward.rs", &lines);
    let fired = is_router_plane(&lines, &in_test)
        && lines.iter().enumerate().any(|(i, line)| {
            !in_test.contains(&(i + 1)) && !is_comment(line) && DIRECT_BUILD.search(line).is_some()
        });
    if !fired {
        failures
            .push("the direct-construction ratchet did not fire on its own fixture".to_string());
    }
    failures
}

fn py_bool(b: bool) -> &'static str {
    if b {
        "True"
    } else {
        "False"
    }
}

fn out_of_line_failures() -> Vec<String> {
    let corpus = Corpus::in_memory([
        (BUILDER_FILE.to_string(), both_builders()),
        (
            "crates/x/src/fwd.rs".to_string(),
            "#[cfg(test)]\nmod fwd_tests;\n\n#[cfg(all(\n    test,\n    feature = \"q\",\n))]\nmod fwd_split_tests;\n\nmod fwd_prod;\n".to_string(),
        ),
        ("crates/x/src/fwd/fwd_tests.rs".to_string(), BARE_CALL.to_string()),
        ("crates/x/src/fwd/fwd_split_tests.rs".to_string(), BARE_CALL.to_string()),
        ("crates/x/src/fwd/fwd_prod.rs".to_string(), BARE_CALL.to_string()),
    ]);
    let (_, own) = face_id_definitions(&corpus);
    let (sites, _) = call_sites(&corpus, &own);
    let flagged: BTreeSet<&str> = sites
        .iter()
        .filter(|s| s.2 == "build_interest_bare")
        .map(|s| s.0.as_str())
        .collect();
    if flagged != BTreeSet::from(["crates/x/src/fwd/fwd_prod.rs"]) {
        return vec![format!(
            "out-of-line test modules: bare sites in {}, want only the undecorated `mod fwd_prod;`",
            py_str_list(&flagged.into_iter().collect::<Vec<_>>())
        )];
    }
    Vec::new()
}

fn own_face_failures() -> Vec<String> {
    let corpus = Corpus::in_memory([
        (BUILDER_FILE.to_string(), both_builders()),
        (
            ROUTER_FACE_ID_FILE.to_string(),
            "pub struct FaceId(pub u64);\n".to_string(),
        ),
        (
            "crates/wz-runtime-tokio/src/fwd.rs".to_string(),
            BARE_CALL.to_string(),
        ),
        (
            "crates/own/src/registry.rs".to_string(),
            "pub(super) type FaceId = u64;\n".to_string(),
        ),
        ("crates/own/src/group.rs".to_string(), BARE_CALL.to_string()),
        (
            "crates/imports/src/fwd.rs".to_string(),
            format!("use r::accept_loop::FaceId;\n{BARE_CALL}"),
        ),
        (
            "crates/fixture/src/fwd.rs".to_string(),
            format!("{BARE_CALL}#[cfg(test)]\nmod tests {{\n    type FaceId = u64;\n}}\n"),
        ),
    ]);
    let mut failures = Vec::new();
    let (router_defined, own) = face_id_definitions(&corpus);
    if !router_defined || own != BTreeSet::from(["crates/own".to_string()]) {
        failures.push(format!(
            "FaceId declarations: router declared {}, own-face crates {}, want True and ['crates/own']",
            py_bool(router_defined),
            py_str_list(&own.iter().collect::<Vec<_>>())
        ));
    }
    let (sites, _) = call_sites(&corpus, &own);
    let flagged: Vec<&str> = sites
        .iter()
        .filter(|s| s.2 == "build_interest_bare" && s.3)
        .map(|s| s.0.as_str())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let want = [
        "crates/fixture/src/fwd.rs",
        "crates/imports/src/fwd.rs",
        "crates/wz-runtime-tokio/src/fwd.rs",
    ];
    if flagged != want {
        failures.push(format!(
            "a crate's own FaceId: router-plane bare sites {}, want {}",
            py_str_list(&flagged),
            py_str_list(&want)
        ));
    }
    failures
}

/// The fixture trees that drive `findings`, each shaped to produce the branches it is named for.
fn branch_fixtures() -> Vec<(&'static str, Vec<(String, String)>)> {
    let s = |p: &str, t: &str| (p.to_string(), t.to_string());
    vec![
        ("gone", vec![s("crates/x/src/a.rs", "fn a() {}\n")]),
        ("nostamp", vec![s(BUILDER_FILE, BARE_BUILDER)]),
        (
            "allstamp",
            vec![s(BUILDER_FILE, STAMPING_BUILDER), s("crates/x/src/y_forward.rs", ROUTER_CALL)],
        ),
        (
            "bare_router",
            vec![
                s(BUILDER_FILE, &both_builders()),
                s("crates/x/src/y_forward.rs", BARE_CALL),
                s("crates/x/src/api.rs", API_CALL),
            ],
        ),
        (
            "unclassified",
            vec![
                s(BUILDER_FILE, STAMPING_BUILDER),
                s(
                    "crates/x/src/y_forward.rs",
                    "fn p(&self, f: FaceId) {\n    let _ = build_interest_unknown();\n    let _ = build_interest_propagated();\n}\n",
                ),
            ],
        ),
        (
            "router_bare",
            vec![
                s(
                    BUILDER_FILE,
                    &format!(
                        "pub fn build_interest_propagated(\n) -> R {{\n    inner()\n}}\n{}",
                        STAMPING_BUILDER.replace("build_interest_propagated", "build_interest_other")
                    ),
                ),
                s("crates/x/src/y_forward.rs", ROUTER_CALL),
                s("crates/x/src/api.rs", API_CALL),
            ],
        ),
        (
            "api_calls_router",
            vec![
                s(BUILDER_FILE, &both_builders()),
                s("crates/x/src/y_forward.rs", ROUTER_CALL),
                s("crates/x/src/api.rs", "fn q(&self) {\n    let _ = build_interest_propagated();\n}\n"),
            ],
        ),
        (
            "direct",
            vec![
                s(BUILDER_FILE, &both_builders()),
                s(
                    "crates/x/src/y_forward.rs",
                    "fn p(&self, f: FaceId) {\n    let _ = build_interest_propagated();\n    let i = InterestOwned {\n    };\n}\n",
                ),
                s("crates/x/src/api.rs", API_CALL),
            ],
        ),
    ]
}

/// The body of a Rust string literal starting at `text`'s first byte (its opening quote): its
/// escapes and line continuations read, and where it ends.
fn rust_literal(text: &str) -> (String, usize) {
    let mut out = String::new();
    let mut chars = text.char_indices().skip(1).peekable();
    while let Some((at, c)) = chars.next() {
        match c {
            '"' => return (out, at + 1),
            '\\' => match chars.next() {
                Some((_, '\n')) => {
                    while chars.peek().is_some_and(|(_, c)| c.is_whitespace()) {
                        chars.next();
                    }
                }
                Some((_, 'n')) => out.push('\n'),
                Some((_, 't')) => out.push('\t'),
                Some((_, other)) => out.push(other),
                None => break,
            },
            c => out.push(c),
        }
    }
    (out, text.len())
}

/// The fragment of each failure branch of `findings`, read off this file's own source: each
/// `out.push(`'s first string literal, its first chunk between placeholders that holds twelve
/// characters or more once stripped (else the whole), cut at forty characters.
fn findings_branches() -> Vec<String> {
    let source = include_str!("router_interest_qos_gate.rs");
    let Some(start) = source.find("\nfn findings(") else {
        return Vec::new();
    };
    let body = &source[start..];
    let body = &body[..body.find("\n}\n").unwrap_or(body.len())];
    let mut wanted = Vec::new();
    let needle = concat!("out", ".push(");
    for (at, _) in body.match_indices(needle) {
        let rest = &body[at + needle.len()..];
        let Some(quote) = rest.find('"') else {
            continue;
        };
        let (literal, _) = rust_literal(&rest[quote..]);
        let mut chunks: Vec<String> = Vec::new();
        let mut current = String::new();
        let mut depth = 0;
        for c in literal.chars() {
            match c {
                '{' => {
                    depth += 1;
                    chunks.push(std::mem::take(&mut current));
                }
                '}' if depth > 0 => depth -= 1,
                c if depth == 0 => current.push(c),
                _ => {}
            }
        }
        chunks.push(current);
        let whole = py::strip(&chunks.concat()).to_string();
        let frag = chunks
            .iter()
            .map(|c| py::strip(c))
            .find(|c| c.chars().count() >= 12)
            .map_or(whole, str::to_string);
        if !frag.is_empty() {
            wanted.push(frag.chars().take(40).collect());
        }
    }
    wanted
}

/// Fire every `findings` failure branch from a fixture tree: (messages produced, branches
/// derived), and a failure for each branch no fixture reached.
fn branch_failures(failures: &mut Vec<String>) -> (usize, usize) {
    let wanted = findings_branches();
    let mut produced: Vec<String> = Vec::new();
    for (label, files) in branch_fixtures() {
        let (got, _) = findings(&Corpus::in_memory(files));
        if got.is_empty() {
            failures.push(format!(
                "fixture `{label}` produced NO finding -- it was built to drive a branch and drove nothing"
            ));
        }
        produced.extend(got);
    }
    for frag in &wanted {
        if !produced.iter().any(|m| m.contains(frag.as_str())) {
            failures.push(format!(
                "no fixture fired the `findings()` branch beginning {} -- the branch population is derived from this file's AST, so a branch added without a fixture reds here",
                py_str(frag)
            ));
        }
    }
    (produced.len(), wanted.len())
}

fn selftest() -> Report {
    let mut failures = predicate_failures();
    failures.extend(out_of_line_failures());
    failures.extend(own_face_failures());
    let (reported, branch_total) = branch_failures(&mut failures);
    let mut report = Report::default();
    if !failures.is_empty() {
        for line in failures {
            report.err(format!("  router-interest-qos SELFTEST FAIL: {line}"));
        }
        report.code = 1;
        return report;
    }
    report.out(format!(
        "  router-interest-qos: selftest {} predicate case(s) OK, plus every one of {branch_total} `findings()` failure branch(es) fired from a fixture ({reported} message(s) collected). The branch population is DERIVED from this file's own syntax tree, not counted by hand",
        CASES.len() + 5
    ));
    report
}

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &RouterInterestQos;

/// The gate.
pub struct RouterInterestQos;

impl Gate for RouterInterestQos {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify router_interest_qos_gate")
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
        if argv.iter().any(|a| a == "--selftest") {
            selftest()
        } else {
            check(cx)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "router_interest_qos_gate");
    }

    #[test]
    fn router_interest_qos_classifies_each_case_as_the_script_does() {
        for (label, rel, body, want) in CASES {
            assert_eq!(case_reports(rel, body), *want, "{label}");
        }
        assert_eq!(predicate_failures(), Vec::<String>::new());
    }

    #[test]
    fn router_interest_qos_reads_an_out_of_line_test_module_by_its_declaration() {
        assert_eq!(out_of_line_failures(), Vec::<String>::new());
    }

    #[test]
    fn router_interest_qos_reads_a_crates_own_face_id_as_api_plane() {
        assert_eq!(own_face_failures(), Vec::<String>::new());
    }

    #[test]
    fn router_interest_qos_fires_every_findings_branch_from_a_fixture() {
        let mut failures = Vec::new();
        let (reported, total) = branch_failures(&mut failures);
        assert_eq!(failures, Vec::<String>::new());
        assert_eq!(total, 14);
        assert!(reported >= total);
    }

    #[test]
    fn router_interest_qos_selftest_passes() {
        let report = selftest();
        assert_eq!(report.code, 0, "{}", report.stderr);
        assert!(report.stdout.starts_with(
            "  router-interest-qos: selftest 17 predicate case(s) OK, plus every one of 14 "
        ));
    }

    #[test]
    fn router_interest_qos_reads_a_path_as_pathlib_does() {
        assert_eq!(with_rs_suffix("crates/x/src/fwd"), "crates/x/src/fwd.rs");
        assert_eq!(with_rs_suffix("crates/a.b"), "crates/a.rs");
        assert_eq!(crate_of("crates/x/src/y.rs"), "crates/x");
        assert_eq!(test_lines("crates/x/tests/a.rs", &["a", "b"]).len(), 2);
    }
}
