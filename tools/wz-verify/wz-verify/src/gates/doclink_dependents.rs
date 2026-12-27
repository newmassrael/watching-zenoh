// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `doclink_dependents`: expand a crate set to every workspace crate whose docs link into one of
//! them, and pin the reader's blind spots (a doc link a macro emits or a `#[doc]` attribute
//! writes, naming a foreign wz crate) empty.
//!
//! The gate `scripts/lib/changed_crate_packages.py` and Layer C0d of `scripts/run-ci.sh` run, as
//! `scripts/wz-verify.sh doclink_dependents`. It is the port of the script of the same name, whose
//! output it gave byte for byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! A crate set expands to every workspace crate whose docs link into one of them, qualified
//! (`[wz_x::Foo]`) or unqualified through the file's imports and the re-export chains, as rustdoc
//! resolves them; the link text, not the dependency graph, is the population that can break. The
//! reader's blind spots (a doc link a macro emits or a `#[doc]` attribute writes, naming a foreign
//! wz crate) are pinned empty.
//!
//! # Differences from the script
//!
//! 1. The files read are the corpus's `crates/**.rs`: the tracked ones and the untracked ones git
//!    does not ignore, where the Python walks the directory (an ignored file outside a `target`
//!    directory is read there and not here). They are read in git's order where the Python takes
//!    the sorted directory walk's, which lists a directory's files before its subdirectories; the
//!    order matters only when one crate re-exports the same name from two crates, where the later
//!    file wins in both.
//! 2. The selftest's synthetic workspaces are in-memory corpora, not temporary directories.

use std::collections::{BTreeMap, BTreeSet};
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

static LINK: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^\s*(?://[/!])\s*.*?\[`?([A-Za-z_][A-Za-z0-9_]*)`?\]",
        pyre::NONE,
    )
});
// Over a file's text and not its lines: rustfmt breaks a long list of names over several.
static USE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^[ \t]*(?:pub\s+)?use\s+(wz_[a-z0-9_]+)::([^;]+);",
        pyre::M,
    )
});
static PUB_USE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^[ \t]*pub\s+use\s+(wz_[a-z0-9_]+)::([^;]+);", pyre::M));
static GLOB_USE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^\s*(?:pub\s+)?use\s+(wz_[a-z0-9_]+)::(?:[^;]*::)?\*\s*;",
        pyre::NONE,
    )
});
static QUAL: LazyLock<Re> = LazyLock::new(|| Re::new(r"\[`?(wz_[a-z0-9_]+)::", pyre::NONE));
static IDENT: LazyLock<Re> = LazyLock::new(|| Re::new(r"\b([A-Za-z_][A-Za-z0-9_]*)\b", pyre::NONE));
static MACRO_HEAD: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"macro_rules!\s+(\w+)\s*\{", pyre::NONE));
static BRACE_SCAN: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#""(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])'|//[^\n]*|[{}]"#,
        pyre::S,
    )
});
static ANY_LINK: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\[`?([A-Za-z_][A-Za-z0-9_:]*)`?\]", pyre::NONE));
static DOC_ATTR: LazyLock<Re> = LazyLock::new(|| Re::new(r#"#\[doc\s*=\s*"([^"]*)""#, pyre::NONE));

const USAGE: &str =
    "doclink_dependents: usage: wz-verify doclink_dependents <crate-name>... | --check-blind-spots | --selftest";

/// The text of a file as `read_text(errors="ignore")` gives it: undecodable bytes dropped,
/// newlines universal.
fn read_ignoring(bytes: &[u8]) -> String {
    let mut text = String::new();
    for chunk in bytes.utf8_chunks() {
        text.push_str(chunk.valid());
    }
    py::universal_newlines(&text)
}

/// (source crate, text) for every crate source file under `dir`, target directories excluded.
fn read_files(corpus: &Corpus, dir: &str) -> Vec<(String, String)> {
    let prefix = format!("{dir}/");
    let mut out = Vec::new();
    for (path, _) in corpus.entries_in(&[format!("{prefix}**/*.rs")]) {
        let Some(rel) = path.strip_prefix(&prefix) else {
            continue;
        };
        if !path.ends_with(".rs") {
            continue;
        }
        let parts: Vec<&str> = rel.split('/').collect();
        if parts.contains(&"target") {
            continue;
        }
        let Ok(Some(bytes)) = corpus.read(path) else {
            continue;
        };
        out.push((parts[0].to_string(), read_ignoring(bytes)));
    }
    out
}

/// The identifiers a `use` statement's tail names.
fn idents(tail: &str) -> Vec<String> {
    IDENT.findall(tail)
}

/// crate (module form) -> {ident: the wz crate it was re-exported from}.
fn reexports(files: &[(String, String)]) -> BTreeMap<String, BTreeMap<String, String>> {
    let mut out: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for (source, text) in files {
        let module = source.replace('-', "_");
        for m in PUB_USE.finditer(text) {
            for ident in idents(m.g(2)) {
                out.entry(module.clone())
                    .or_default()
                    .insert(ident, m.g(1).to_string());
            }
        }
    }
    out
}

/// Walk `module::ident` back to the crate that first exported it.
fn origin(module: &str, ident: &str, chain: &BTreeMap<String, BTreeMap<String, String>>) -> String {
    let mut module = module.to_string();
    let mut seen = BTreeSet::from([module.clone()]);
    loop {
        let next = chain.get(&module).and_then(|m| m.get(ident));
        match next {
            Some(next) if !seen.contains(next) => {
                seen.insert(next.clone());
                module = next.clone();
            }
            _ => return module,
        }
    }
}

/// The `use wz_x::..` map of one file: identifier -> crate (module form).
fn imports(text: &str) -> BTreeMap<String, String> {
    let mut imported = BTreeMap::new();
    for m in USE.finditer(text) {
        for ident in idents(m.g(2)) {
            imported.insert(ident, m.g(1).to_string());
        }
    }
    imported
}

/// target crate name -> the crate names whose docs link into it.
pub fn edges(files: &[(String, String)]) -> BTreeMap<String, BTreeSet<String>> {
    let mut graph: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let chain = reexports(files);
    let mut add = |target_module: &str, source: &str| {
        graph
            .entry(target_module.replace('_', "-"))
            .or_default()
            .insert(source.to_string());
    };
    for (source, text) in files {
        let lines = py::splitlines(text);
        let imported = imports(text);
        let globs: BTreeSet<&str> = lines
            .iter()
            .filter_map(|line| GLOB_USE.match_(line).map(|g| g.g(1)))
            .collect();
        for target in globs {
            add(target, source.as_str());
        }
        for line in &lines {
            for target in QUAL.findall(line) {
                add(&target, source.as_str());
            }
            if let Some(m) = LINK.match_(line) {
                if let Some(direct) = imported.get(m.g(1)) {
                    add(direct.as_str(), source.as_str());
                    add(&origin(direct, m.g(1), &chain), source.as_str());
                }
            }
        }
    }
    graph
}

/// (name, body) for every `macro_rules!`, the body closed by its own brace.
pub fn macro_bodies(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for head in MACRO_HEAD.finditer(text) {
        let from = head.end();
        let mut depth = 1;
        for tok in BRACE_SCAN.finditer(&text[from..]) {
            match tok.whole() {
                "{" => depth += 1,
                "}" => {
                    depth -= 1;
                    if depth == 0 {
                        out.push((
                            head.g(1).to_string(),
                            text[from..from + tok.start()].to_string(),
                        ));
                        break;
                    }
                }
                _ => {}
            }
        }
    }
    out
}

/// The blind spots' findings over the crates under `dir`, sorted and unique.
pub fn blind_spot_findings(corpus: &Corpus, dir: &str) -> Vec<String> {
    let prefix = format!("{dir}/");
    let crate_modules: BTreeSet<String> = corpus
        .entries_in(&[format!("{prefix}*/Cargo.toml")])
        .map(|(path, _)| path)
        .filter_map(|p| {
            let rest = p.strip_prefix(&prefix)?;
            let (name, file) = rest.split_once('/')?;
            (file == "Cargo.toml").then(|| name.replace('-', "_"))
        })
        .collect();
    let mut findings = BTreeSet::new();
    for (source, text) in read_files(corpus, dir) {
        let lines = py::splitlines(&text);
        let joined = lines.join("\n");
        let own = source.replace('-', "_");
        let imported = imports(&joined);
        let foreign = |target: &str| -> Option<String> {
            let head = target.split("::").next().unwrap_or(target);
            if head.starts_with("wz_") {
                return (crate_modules.contains(head) && head != own).then(|| head.to_string());
            }
            imported.get(head).cloned()
        };
        for line in &lines {
            for body in DOC_ATTR.findall(line) {
                for target in ANY_LINK.findall(&body) {
                    if let Some(owner) = foreign(&target) {
                        findings.insert(format!(
                            "{source}: #[doc] attribute links [{target}] -> {owner}"
                        ));
                    }
                }
            }
        }
        if joined.contains("macro_rules!") {
            for (name, body) in macro_bodies(&joined) {
                for line in py::splitlines(&body) {
                    if !line.contains("#[doc") && !line.contains("///") {
                        continue;
                    }
                    for target in ANY_LINK.findall(line) {
                        if let Some(owner) = foreign(&target) {
                            findings.insert(format!(
                                "{source}: macro {name}! emits [{target}] -> {owner}"
                            ));
                        }
                    }
                }
            }
        }
    }
    findings.into_iter().collect()
}

fn check_blind_spots(corpus: &Corpus, dir: &str) -> Report {
    let findings = blind_spot_findings(corpus, dir);
    let mut report = Report::default();
    if !findings.is_empty() {
        report.err(format!(
            "doclink_dependents: BLIND SPOT NOW OCCUPIED -- {} doc link(s) this reader cannot attribute:",
            findings.len()
        ));
        for f in &findings {
            report.err(format!("  - {f}"));
        }
        report.err(
            "  A link emitted by a macro, or written in a #[doc] attribute, lands in the\n  EXPANSION site rather than in the file read here, so the crate edge it\n  creates is missed and pre-push gate 4 measures one crate too few. This was\n  measured empty at R311y796; it is not any more. Teach edges() to read the\n  spelling above, or record why that edge does not need the gate.",
        );
        report.code = 1;
        return report;
    }
    report.out("doclink_dependents: blind spots empty (no macro- or attribute-emitted doc link names a foreign wz crate)");
    report
}

const MACRO_EMITTING: &str =
    "macro_rules! m {\n    () => {\n        /// see [@LINK@]\n        fn f() {}\n    };\n}\n";

/// Each crate's source, by crate.
type Sources = Vec<(&'static str, String)>;

/// The blind-spot cases: (what, sources by crate, exit code wanted).
fn blind_spot_cases() -> Vec<(&'static str, Sources, u8)> {
    let emitting = |link: &str| MACRO_EMITTING.replace("@LINK@", link);
    vec![
        (
            "a foreign crate's link inside a macro",
            vec![("wz-a", emitting("wz_b::Thing")), ("wz-b", String::new())],
            1,
        ),
        (
            "a link to the file's own crate",
            vec![("wz-a", emitting("wz_a::Thing")), ("wz-b", String::new())],
            0,
        ),
        (
            "a wz_ name that is no crate (a C-ABI function)",
            vec![("wz-a", emitting("wz_live_push")), ("wz-b", String::new())],
            0,
        ),
        (
            "a foreign link after an indented macro, outside it",
            vec![
                (
                    "wz-a",
                    "mod t {\n    macro_rules! q {\n        () => { 1 };\n    }\n    /// see [wz_b::Thing]\n    fn g() {}\n}\n".to_string(),
                ),
                ("wz-b", String::new()),
            ],
            0,
        ),
    ]
}

fn blind_spot_rc(sources: &[(&str, String)]) -> u8 {
    let mut files: Vec<(String, String)> = Vec::new();
    for (krate, text) in sources {
        files.push((
            format!("crates/{krate}/Cargo.toml"),
            "[package]\nname = \"x\"\n".to_string(),
        ));
        files.push((format!("crates/{krate}/src/lib.rs"), text.clone()));
    }
    let corpus = Corpus::in_memory(files.iter().map(|(p, t)| (p.as_str(), t.as_str())));
    check_blind_spots(&corpus, "crates").code
}

const INDENTED: &str = "mod t {\n    macro_rules! quiet {\n        () => { \"{\\\"k\\\": 1}\" };\n    }\n    /// links [wz_x_thing] which no macro emitted\n    fn after() {}\n}\n";
const LOUD: &str =
    "macro_rules! loud {\n    () => {\n        /// see [wz_y_item]\n        fn f() {}\n    };\n}\n";

/// A synthetic workspace: an unqualified link through an import and the crate it re-exports, a
/// qualified link, and a build's output under `target/`, which is not read.
const EDGE_SOURCES: [(&str, &str); 5] = [
    (
        "crates/wz-a/src/lib.rs",
        "use wz_b::Thing;\n/// see [`Thing`]\npub fn f() {}\n",
    ),
    ("crates/wz-b/src/lib.rs", "pub use wz_c::Thing;\n"),
    ("crates/wz-c/src/lib.rs", "pub struct Thing;\n"),
    (
        "crates/wz-d/src/lib.rs",
        "/// [`wz_c::Thing`]\npub fn g() {}\n",
    ),
    ("crates/wz-e/target/debug/out.rs", "/// [`wz_c::Thing`]\n"),
];

/// The edges of `EDGE_SOURCES`, written as the script prints a dict of lists, and the wanted ones.
fn edge_case() -> (String, String) {
    let render = |graph: Vec<(String, Vec<String>)>| -> String {
        let items: Vec<String> = graph
            .into_iter()
            .map(|(target, sources)| format!("{}: {}", py_str(&target), py_str_list(&sources)))
            .collect();
        format!("{{{}}}", items.join(", "))
    };
    let corpus = Corpus::in_memory(EDGE_SOURCES);
    let got = edges(&read_files(&corpus, "crates"))
        .into_iter()
        .map(|(target, sources)| (target, sources.into_iter().collect()))
        .collect();
    let want = vec![
        ("wz-b".to_string(), vec!["wz-a".to_string()]),
        (
            "wz-c".to_string(),
            vec!["wz-a".to_string(), "wz-d".to_string()],
        ),
    ];
    (render(got), render(want))
}

/// The selftest's first failure, or None when every case holds.
fn selftest_failure() -> Option<String> {
    let found = macro_bodies(INDENTED);
    let names: Vec<&str> = found.iter().map(|(n, _)| n.as_str()).collect();
    let quiet = found.iter().rev().find(|(n, _)| n == "quiet");
    if names
        .iter()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .copied()
        .collect::<Vec<_>>()
        != ["quiet"]
        || quiet.is_some_and(|(_, body)| body.contains("wz_x_thing"))
    {
        return Some("an indented macro swallowed the file tail".to_string());
    }
    let loud = macro_bodies(LOUD);
    if !loud
        .iter()
        .rev()
        .find(|(n, _)| n == "loud")
        .is_some_and(|(_, body)| body.contains("wz_y_item"))
    {
        return Some("a column-0 macro lost its own body".to_string());
    }
    let (got, want) = edge_case();
    if got != want {
        return Some(format!("edges {got}, wanted {want}"));
    }
    for (what, sources, want) in blind_spot_cases() {
        let got = blind_spot_rc(&sources);
        if got != want {
            return Some(format!("{what}: check returned {got}, wanted {want}"));
        }
    }
    None
}

/// The gate.
pub struct DoclinkDependents;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &DoclinkDependents;

impl Gate for DoclinkDependents {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify doclink_dependents")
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

    /// The crates whose doc-link dependents the doc lanes name.
    #[cfg(test)]
    fn lane_forms(&self) -> &'static [&'static [&'static str]] {
        &[
            &["wz-session-core"],
            &["wz-session-core-test-support"],
            &["wz-ap-demo"],
        ]
    }

    fn check_args(&self) -> &'static [&'static str] {
        &["--check-blind-spots"]
    }

    fn check(&self, cx: &Context) -> Report {
        match cx.corpus() {
            Ok(corpus) => check_blind_spots(corpus, "crates"),
            Err(e) => Report::refused(format!("doclink_dependents: {e}")),
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        match selftest_failure() {
            Some(failure) => {
                Report::refused(format!("doclink_dependents: selftest FAIL: {failure}"))
            }
            None => {
                let mut report = Report::default();
                report.out("doclink_dependents: selftest OK (an indented macro closes at its own brace; the blind-spot check reports a foreign macro link and nothing else)");
                report
            }
        }
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let lone = |flag: &str| -> Option<Report> {
            let mut report = Report::default();
            report.err(format!(
                "doclink_dependents: {flag} takes no other argument"
            ));
            report.code = 2;
            (argv.len() != 1).then_some(report)
        };
        let Some(first) = argv.first() else {
            let mut report = Report::default();
            report.err(USAGE);
            report.code = 2;
            return report;
        };
        if first == "--selftest" {
            return lone(first.as_str()).unwrap_or_else(|| self.selftest(cx));
        }
        if first == "--check-blind-spots" {
            return lone(first.as_str()).unwrap_or_else(|| self.check(cx));
        }
        let corpus = match cx.corpus() {
            Ok(corpus) => corpus,
            Err(e) => return Report::refused(format!("doclink_dependents: {e}")),
        };
        let graph = edges(&read_files(corpus, "crates"));
        let mut out: BTreeSet<&str> = argv.iter().map(String::as_str).collect();
        for krate in argv {
            if let Some(sources) = graph.get(krate) {
                out.extend(sources.iter().map(String::as_str));
            }
        }
        let mut report = Report::default();
        for name in out {
            report.out(name);
        }
        report
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "doclink_dependents");
    }

    #[test]
    fn doclink_dependents_selftest_holds() {
        assert_eq!(selftest_failure(), None);
    }

    #[test]
    fn doclink_dependents_reads_a_synthetic_workspace_but_not_its_build_output() {
        let (got, want) = edge_case();
        assert_eq!(got, want);
        assert_eq!(want, "{'wz-b': ['wz-a'], 'wz-c': ['wz-a', 'wz-d']}");
    }

    #[test]
    fn doclink_dependents_each_blind_spot_case_gives_its_code() {
        for (what, sources, want) in blind_spot_cases() {
            assert_eq!(blind_spot_rc(&sources), want, "{what}");
        }
    }

    #[test]
    fn doclink_dependents_resolves_qualified_unqualified_reexported_and_glob_links() {
        let files = vec![
            ("wz-core".to_string(), "pub struct Thing;\n".to_string()),
            (
                "wz-mid".to_string(),
                "pub use wz_core::Thing;\n".to_string(),
            ),
            (
                "wz-a".to_string(),
                "use wz_mid::Thing;\n/// see [`Thing`]\nfn f() {}\n".to_string(),
            ),
            ("wz-b".to_string(), "/// see [wz_core::Thing]\n".to_string()),
            ("wz-c".to_string(), "use wz_core::*;\n".to_string()),
            (
                "wz-d".to_string(),
                "use wz_core::Thing;\n// see [Thing]\n".to_string(),
            ),
        ];
        let graph = edges(&files);
        let into_core: Vec<&str> = graph["wz-core"].iter().map(String::as_str).collect();
        assert_eq!(into_core, ["wz-a", "wz-b", "wz-c"]);
        assert_eq!(
            graph["wz-mid"]
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            ["wz-a"]
        );
    }

    /// An import and a re-export whose lists of names are broken over lines are read as those on one
    /// line are. Turned red by a reader that takes the statements line by line.
    #[test]
    fn doclink_dependents_reads_a_use_broken_over_lines() {
        let files = vec![
            (
                "wz-mid".to_string(),
                "pub use wz_core::link::{\n    Other,\n    Thing,\n};\n".to_string(),
            ),
            (
                "wz-a".to_string(),
                "use wz_mid::glue::{\n    Another,\n    Thing,\n};\n/// see [`Thing`]\nfn f() {}\n"
                    .to_string(),
            ),
        ];
        let graph = edges(&files);
        assert!(graph["wz-core"].contains("wz-a"), "{graph:?}");
        assert!(graph["wz-mid"].contains("wz-a"), "{graph:?}");
    }

    #[test]
    fn doclink_dependents_reads_a_doc_attribute_link_as_a_blind_spot() {
        let corpus = Corpus::in_memory([
            ("crates/wz-a/Cargo.toml", ""),
            (
                "crates/wz-a/src/lib.rs",
                "#[doc = \"see [wz_b::X]\"]\nfn f() {}\n",
            ),
            ("crates/wz-b/Cargo.toml", ""),
        ]);
        assert_eq!(
            blind_spot_findings(&corpus, "crates"),
            ["wz-a: #[doc] attribute links [wz_b::X] -> wz_b"]
        );
    }

    #[test]
    fn doclink_dependents_refuses_an_empty_argument_list_and_a_flag_with_company() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let none = DoclinkDependents.main(&cx, &[]);
        assert_eq!(
            (none.code, none.stderr.as_str()),
            (2, format!("{USAGE}\n").as_str())
        );
        let argv = ["--selftest".to_string(), "x".to_string()];
        let both = DoclinkDependents.main(&cx, &argv);
        assert_eq!(
            (both.code, both.stderr.as_str()),
            (
                2,
                "doclink_dependents: --selftest takes no other argument\n"
            )
        );
    }
}
