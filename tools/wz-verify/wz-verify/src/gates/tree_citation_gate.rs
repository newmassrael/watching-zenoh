// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `tree-citation`: a `path:LINE` citation of this tree must name a line the tree has.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! tree_citation_gate`. It is the port of the script of the same name, whose output it gave byte
//! for byte; that script is deleted, and the rule is this file's. Docstrings are read from the
//! Python syntax (`wz_corpus::pyparse`). `scripts/append-round.sh` runs `--prose` on a round's
//! prose files before the entry is appended.
//!
//! # The rule
//!
//! A `path:LINE` citation of this tree names a line the tree has. A citation is a path whose first
//! segment is a top-level directory of the tracked files, then `:LINE` or `:FIRST-LAST`; it must
//! name a tracked file and its last line must be inside it. A path inside a submodule, one whose
//! first two segments name nothing tracked, and a bare file name are not graded. `--check` reads
//! the comments of the tracked sources, scripts and hooks, not their code or Markdown; `--prose`
//! reads the files it is handed, a round's prose before it freezes.
//!
//! # Differences from the script
//!
//! 1. The tree is the corpus's: tracked files and the untracked ones git does not ignore, where
//!    the script lists `git ls-files -s`.
//! 2. `--prose` reads the files it is handed from the disk (they are a round's prose, not the
//!    tree's), and its advice looks for a symbol as a whole word in the corpus's files under
//!    `crates/`, where the script asks `git grep -w -F` of the tracked ones.
//! 3. A failed selftest assertion is printed as `AssertionError: <message>` on stderr, not as a
//!    traceback.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::LazyLock;

use wz_corpus::ast::{C, K};
use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, pyparse, Corpus};

use crate::gate::{Context, Gate, Origin, Reads, Report};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &[
        "the location of the tree",
        "the prose files the command line names",
    ],
};

/// What a run of the selftest alone reads (`Gate::selftest_reads`), as its run over this
/// repository traces it.
pub const SELFTEST_READS: Reads = Reads {
    graph: false,
    paths: &[],
    env: &[],
    outside: &[],
};

static CITE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"(?<![A-Za-z0-9_./-])([A-Za-z0-9_.][A-Za-z0-9_.-]*/[A-Za-z0-9_./-]*\.[A-Za-z0-9]+):(\d+)(?:-(\d+))?",
        pyre::NONE,
    )
});
static SYMBOL: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"`((?:[A-Za-z_][A-Za-z0-9_]*::)+([A-Za-z_][A-Za-z0-9_]*))(?:\(\))?`",
        pyre::NONE,
    )
});

/// Comment syntax by file: `//` languages and `#` languages.
const SLASH_EXT: [&str; 6] = [".rs", ".c", ".h", ".cc", ".cpp", ".hpp"];
const HASH_EXT: [&str; 6] = [".py", ".sh", ".toml", ".yaml", ".yml", ".cmake"];
const HASH_NAMES: [&str; 1] = ["CMakeLists.txt"];
/// Generated output and other projects' trees kept in this repository.
const NOT_OURS: [&str; 3] = ["out/", "third-party/", "docs/.atomic/"];

/// The gate.
pub struct TreeCitation;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &TreeCitation;

/// What the tree holds: files, the directories above them, the submodules, and each file's
/// line count (read on first ask).
pub struct Tree<'c> {
    corpus: Option<&'c Corpus>,
    files: BTreeSet<String>,
    gitlinks: BTreeSet<String>,
    lines: RefCell<HashMap<String, usize>>,
    dirs: HashSet<String>,
    tops: HashSet<String>,
}

impl<'c> Tree<'c> {
    fn new(
        corpus: Option<&'c Corpus>,
        files: BTreeSet<String>,
        gitlinks: BTreeSet<String>,
        lines: HashMap<String, usize>,
    ) -> Tree<'c> {
        let mut dirs = HashSet::new();
        let mut tops = HashSet::new();
        for path in files.iter().chain(&gitlinks) {
            let parts: Vec<&str> = path.split('/').collect();
            tops.insert(parts[0].to_string());
            for i in 1..parts.len() {
                dirs.insert(parts[..i].join("/"));
            }
        }
        Tree {
            corpus,
            files,
            gitlinks,
            lines: RefCell::new(lines),
            dirs,
            tops,
        }
    }

    fn of_corpus(corpus: &'c Corpus) -> Tree<'c> {
        let mut files = BTreeSet::new();
        let mut gitlinks = BTreeSet::new();
        for (path, entry) in corpus.entries() {
            if entry.is_blob() {
                files.insert(path.clone());
            } else {
                gitlinks.insert(path.clone());
            }
        }
        Tree::new(Some(corpus), files, gitlinks, HashMap::new())
    }

    fn line_count(&self, path: &str) -> usize {
        if let Some(&n) = self.lines.borrow().get(path) {
            return n;
        }
        let data = self
            .corpus
            .and_then(|c| c.read(path).ok().flatten())
            .unwrap_or(&[]);
        let mut n = data.iter().filter(|&&b| b == b'\n').count();
        if !data.is_empty() && !data.ends_with(b"\n") {
            n += 1;
        }
        self.lines.borrow_mut().insert(path.to_string(), n);
        n
    }
}

/// None when the citation is not this tree's to grade or resolves; else why it does not.
fn judge(tree: &Tree, path: &str, first: u128, last: u128) -> Option<String> {
    let path = path.strip_prefix("./").unwrap_or(path);
    let parts: Vec<&str> = path.split('/').collect();
    if !tree.tops.contains(parts[0]) {
        return None;
    }
    if (1..=parts.len()).any(|i| tree.gitlinks.contains(&parts[..i].join("/"))) {
        return None;
    }
    if parts.len() > 2 {
        let second = parts[..2].join("/");
        if !tree.dirs.contains(&second) && !tree.files.contains(&second) {
            return None;
        }
    }
    if !tree.files.contains(path) {
        return Some(format!("`{path}` is not a tracked file"));
    }
    if last < first {
        return Some(format!("the range {first}-{last} runs backwards"));
    }
    let n = tree.line_count(path);
    if last > n as u128 {
        return Some(format!(
            "line {last} is past the end of `{path}` ({n} lines)"
        ));
    }
    None
}

fn number(digits: &str) -> u128 {
    digits.parse().unwrap_or(u128::MAX)
}

fn citations(text: &str) -> Vec<(String, u128, u128)> {
    CITE.finditer(text)
        .iter()
        .map(|m| {
            let first = number(m.g(2));
            let last = m.get(3).map_or(first, number);
            let path = m.g(1);
            let path = path.strip_prefix("./").unwrap_or(path);
            (path.to_string(), first, last)
        })
        .collect()
}

/// The file name and `"." + its last suffix` ("" when it has none).
fn name_ext(rel: &str) -> (&str, String) {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    let ext = match name.rsplit_once('.') {
        Some((_, suffix)) => format!(".{suffix}"),
        None => String::new(),
    };
    (name, ext)
}

/// `(line number, comment text)` of a source or script file.
fn comment_lines(rel: &str, text: &str) -> Vec<(usize, String)> {
    let (name, ext) = name_ext(rel);
    let mut out = Vec::new();
    let lines = py::splitlines(text);
    if SLASH_EXT.contains(&ext.as_str()) {
        for (i, line) in lines.iter().enumerate() {
            let stripped = py::lstrip(line);
            if let Some(at) = line.find("//") {
                out.push((i + 1, line[at..].to_string()));
            } else if stripped.starts_with('*') || stripped.starts_with("/*") {
                out.push((i + 1, line.to_string()));
            }
        }
    } else if HASH_EXT.contains(&ext.as_str())
        || HASH_NAMES.contains(&name)
        || rel.starts_with(".githooks/")
    {
        for (i, line) in lines.iter().enumerate() {
            if py::lstrip(line).starts_with('#') {
                out.push((i + 1, line.to_string()));
            } else if let Some(at) = line.find(" #") {
                out.push((i + 1, line[at..].to_string()));
            }
        }
        if ext == ".py" {
            out.extend(docstrings(text));
        }
    }
    out
}

/// Each line of every module, class and function docstring, numbered.
fn docstrings(text: &str) -> Vec<(usize, String)> {
    let Ok(tree) = pyparse::parse(text) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for node in tree.walk(tree.root) {
        let body = match tree.kind(node) {
            K::Module { body } | K::ClassDef { body, .. } | K::FunctionDef { body, .. } => body,
            _ => continue,
        };
        let Some(&first) = body.first() else {
            continue;
        };
        let K::Expr(value) = tree.kind(first) else {
            continue;
        };
        let K::Constant(C::Str(doc)) = tree.kind(*value) else {
            continue;
        };
        let line = tree.line(*value) as usize;
        for (k, part) in py::splitlines(doc).iter().enumerate() {
            out.push((line + k, part.to_string()));
        }
    }
    out
}

fn comment_population(tree: &Tree) -> Vec<String> {
    tree.files
        .iter()
        .filter(|rel| !NOT_OURS.iter().any(|p| rel.starts_with(p)))
        .filter(|rel| {
            let (name, ext) = name_ext(rel);
            SLASH_EXT.contains(&ext.as_str())
                || HASH_EXT.contains(&ext.as_str())
                || HASH_NAMES.contains(&name)
                || rel.starts_with(".githooks/")
        })
        .cloned()
        .collect()
}

/// Findings, and how many in-tree citations were graded.
fn grade(tree: &Tree, sources: &[(String, Vec<(usize, String)>)]) -> (Vec<String>, usize) {
    let mut findings = Vec::new();
    let mut graded = 0;
    for (rel, lines) in sources {
        for (number, text) in lines {
            for (path, first, last) in citations(text) {
                let why = judge(tree, &path, first, last);
                if why.is_none() && !in_tree(tree, &path) {
                    continue;
                }
                graded += 1;
                if let Some(why) = why {
                    let range = if first == last {
                        String::new()
                    } else {
                        format!("-{last}")
                    };
                    findings.push(format!("{rel}:{number}: {path}:{first}{range} -- {why}"));
                }
            }
        }
    }
    (findings, graded)
}

/// Whether `judge` graded this path rather than skipping it.
fn in_tree(tree: &Tree, path: &str) -> bool {
    let top = path.split('/').next().unwrap_or(path);
    tree.files.contains(path) && tree.tops.contains(top)
}

/// Backticked qualified symbols whose last segment no file under `crates/` names as a word.
fn advise_symbols(corpus: &Corpus, texts: &[(String, String)]) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let crates: Vec<&str> = corpus
        .files()
        .iter()
        .filter(|f| f.path().starts_with("crates/"))
        .filter_map(|f| f.text().ok())
        .collect();
    for (rel, text) in texts {
        for m in SYMBOL.finditer(text) {
            let (full, last) = (m.g(1), m.g(2));
            if !seen.insert(full.to_string()) {
                continue;
            }
            let word = Re::new(
                &format!(r"(?<![A-Za-z0-9_]){}(?![A-Za-z0-9_])", pyre::escape(last)),
                pyre::NONE,
            );
            if !crates.iter().any(|t| word.is_match(t)) {
                out.push(format!(
                    "{rel}: `{full}` -- `{last}` appears nowhere under crates/"
                ));
            }
        }
    }
    out
}

fn ensure(ok: bool, message: impl FnOnce() -> String) -> Result<(), String> {
    if ok {
        Ok(())
    } else {
        Err(message())
    }
}

fn fixture() -> Tree<'static> {
    let set = |items: &[&str]| items.iter().map(|s| s.to_string()).collect();
    Tree::new(
        None,
        set(&["crates/a/src/lib.rs", "scripts/x.sh", "docs/notes.md"]),
        set(&["vendor/sub"]),
        [
            ("crates/a/src/lib.rs", 10),
            ("scripts/x.sh", 3),
            ("docs/notes.md", 4),
        ]
        .iter()
        .map(|(p, n)| (p.to_string(), *n))
        .collect(),
    )
}

/// The selftest's judgements: path, first, last and what the reason must hold (none: no
/// reason).
const CASES: &[(&str, u128, u128, Option<&str>)] = &[
    ("crates/a/src/lib.rs", 5, 5, None),
    ("crates/a/src/lib.rs", 1, 10, None),
    ("docs/notes.md", 4, 4, None),
    ("./scripts/x.sh", 3, 3, None),
    ("crates/zz/src/lib.rs", 3, 3, None),
    ("vendor/sub/src/x.c", 9, 9, None),
    ("upstream/src/hello.rs", 62, 66, None),
    ("crates/a/src/lib.rs", 11, 11, Some("past the end")),
    ("crates/a/src/lib.rs", 4, 12, Some("past the end")),
    ("crates/a/src/gone.rs", 3, 3, Some("not a tracked file")),
    ("crates/a/src/lib.rs", 7, 3, Some("runs backwards")),
];

fn sources_of(rel: &str, text: &str) -> Vec<(String, Vec<(usize, String)>)> {
    vec![(rel.to_string(), comment_lines(rel, text))]
}

/// The script's selftest, assertion by assertion.
fn selftest_cases() -> Result<(), String> {
    let tree = fixture();
    for (path, first, last, want) in CASES {
        let got = judge(&tree, path, *first, *last);
        match want {
            None => ensure(got.is_none(), || {
                format!(
                    "selftest: {path}:{first}-{last} refused: {}",
                    got.clone().unwrap_or_default()
                )
            })?,
            Some(want) => ensure(got.as_deref().is_some_and(|g| g.contains(want)), || {
                let shown = got
                    .as_deref()
                    .map_or_else(|| "None".to_string(), crate::text::py_str);
                format!("selftest: {path}:{first}-{last} gave {shown}")
            })?,
        }
    }
    let cited = citations("see lib.rs:4061 and crates/a/src/lib.rs:4-6.");
    ensure(cited == [("crates/a/src/lib.rs".to_string(), 4, 6)], || {
        "citations of a bare name and a range".to_string()
    })?;
    let gone = "crates/a/src/gone.rs:3";
    let rust = format!("let s = \"{gone}\";\n// see {gone}\n/// and crates/a/src/lib.rs:2\n");
    let (found, graded) = grade(&tree, &sources_of("f.rs", &rust));
    ensure(
        found.len() == 1 && found[0].starts_with(concat!("f.rs", ":2:")),
        || format!("selftest: rust {found:?}"),
    )?;
    ensure(graded == 2, || format!("selftest: rust graded {graded}"))?;
    let python = format!(
        "\"\"\"Module.\n\nSee {gone}.\n\"\"\"\nX = \"{gone}\"\n# {gone}\ny = 1  # {gone}\n"
    );
    let (found, _) = grade(&tree, &sources_of("f.py", &python));
    let mut lines: Vec<&str> = found
        .iter()
        .map(|f| f.split(':').nth(1).unwrap_or(""))
        .collect();
    lines.sort();
    ensure(lines == ["3", "6", "7"], || {
        format!("selftest: python {found:?}")
    })?;
    let sh = format!("echo \"{gone}\"\n# {gone}\n");
    let (found, _) = grade(&tree, &sources_of(".githooks/pre-x", &sh));
    ensure(found.len() == 1, || format!("selftest: hook {found:?}"))?;
    ensure(
        comment_lines("docs/notes.md", &format!("| R1 | {gone} |\n")).is_empty(),
        || "selftest: markdown was read".to_string(),
    )?;
    let population = comment_population(&tree);
    ensure(
        population == ["crates/a/src/lib.rs", "scripts/x.sh"],
        || format!("selftest: population {population:?}"),
    )
}

fn assertion(message: String) -> Report {
    Report::refused(format!("AssertionError: {message}"))
}

fn finish(
    findings: Vec<String>,
    graded: usize,
    what: String,
    checking: bool,
    mut report: Report,
) -> Report {
    if !findings.is_empty() {
        report.err(format!(
            "tree-citation: FAIL -- {} citation(s) of this tree name no such line:",
            findings.len()
        ));
        for f in findings {
            report.err(format!("  - {f}"));
        }
        report.err("  Re-point each at the line it means now; a citation that cannot be kept true");
        report.err("  names the symbol instead of the line.");
        report.code = 1;
        return report;
    }
    if checking && graded == 0 {
        report.err(format!(
            "tree-citation: FAIL -- read {what} and graded 0 citations; a reader that lost its \
             subject reports a clean surface"
        ));
        report.code = 1;
        return report;
    }
    report.out(format!(
        "  tree-citation: {what}, {graded} citation(s) of this tree resolve"
    ));
    report
}

fn check(corpus: &Corpus) -> Report {
    let tree = Tree::of_corpus(corpus);
    let population = comment_population(&tree);
    let sources: Vec<(String, Vec<(usize, String)>)> = population
        .iter()
        .map(|rel| {
            let text = corpus
                .text(rel)
                .ok()
                .flatten()
                .map(py::universal_newlines)
                .unwrap_or_default();
            (rel.clone(), comment_lines(rel, &text))
        })
        .collect();
    let (findings, graded) = grade(&tree, &sources);
    let what = format!("{} source and script file(s)", population.len());
    finish(findings, graded, what, true, Report::default())
}

/// The prose files a mode names, read from the disk.
const PROSE: &str = "the prose files the command line names";

fn prose(corpus: &Corpus, cx: &Context, files: &[String]) -> Report {
    let tree = Tree::of_corpus(corpus);
    let mut texts: Vec<(String, String)> = Vec::new();
    for f in files {
        let path = std::path::Path::new(f);
        let path = if path.is_absolute() {
            path.to_path_buf()
        } else {
            cx.root().join(path)
        };
        match cx.tracer().outside(PROSE).read(&path) {
            Ok(bytes) => texts.push((
                f.clone(),
                py::universal_newlines(&py::decode_replace(&bytes)),
            )),
            Err(e) => {
                return Report::refused(format!(
                    "FileNotFoundError: [Errno 2] {e}: {}",
                    crate::text::py_str(f)
                ))
            }
        }
    }
    let sources: Vec<(String, Vec<(usize, String)>)> = texts
        .iter()
        .map(|(f, t)| {
            let lines = py::splitlines(t)
                .into_iter()
                .enumerate()
                .map(|(i, l)| (i + 1, l.to_string()))
                .collect();
            (f.clone(), lines)
        })
        .collect();
    let (findings, graded) = grade(&tree, &sources);
    let mut report = Report::default();
    for line in advise_symbols(corpus, &texts) {
        report.out(format!("  tree-citation: advice: {line}"));
    }
    let what = format!("{} prose file(s)", files.len());
    finish(findings, graded, what, false, report)
}

impl Gate for TreeCitation {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify tree_citation_gate")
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

    /// A round's prose, which the round files append; any prose file stands for it.
    #[cfg(test)]
    fn lane_forms(&self) -> &'static [&'static [&'static str]] {
        &[&["--prose", "tools/wz-verify/README.md"]]
    }

    fn check(&self, cx: &Context) -> Report {
        self.main(cx, &["--check".to_string()])
    }

    fn selftest(&self, cx: &Context) -> Report {
        self.main(cx, &["--selftest".to_string()])
    }

    /// The script's own argv reading: `--selftest`, `--check` or `--prose FILE...`, every mode
    /// after the selftest's assertions.
    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        if let Err(message) = selftest_cases() {
            return assertion(message);
        }
        if argv == ["--selftest"] {
            let mut report = Report::default();
            report.out("tree-citation: selftest ok");
            return report;
        }
        let corpus = match cx.corpus() {
            Ok(corpus) => corpus,
            Err(e) => {
                return Report::refused(format!(
                    "tree-citation: FAIL -- `git ls-files` exited 128: {e}"
                ))
            }
        };
        if argv == ["--check"] {
            return check(corpus);
        }
        if argv.first().is_some_and(|a| a == "--prose") {
            if argv.len() == 1 {
                return Report::refused("tree-citation: FAIL -- --prose was given no file");
            }
            return prose(corpus, cx, &argv[1..]);
        }
        let mut report = Report::refused(
            "usage: wz-verify tree_citation_gate --check | --prose FILE... | --selftest",
        );
        report.code = 2;
        report
    }
}

#[cfg(test)]
mod tests {
    use super::{
        check, citations, comment_lines, docstrings, fixture, judge, selftest_cases, CASES,
    };
    use wz_corpus::Corpus;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "tree_citation_gate");
    }

    #[test]
    fn tree_citation_gate_judges_every_selftest_case() {
        let tree = fixture();
        for (path, first, last, want) in CASES {
            let got = judge(&tree, path, *first, *last);
            match want {
                None => assert_eq!(got, None, "{path}"),
                Some(want) => assert!(got.unwrap().contains(want), "{path}"),
            }
        }
    }

    #[test]
    fn tree_citation_gate_selftest_assertions_hold() {
        assert_eq!(selftest_cases(), Ok(()));
    }

    #[test]
    fn tree_citation_gate_reads_comments_and_docstrings_only() {
        assert_eq!(
            citations("x crates/a/b.rs:07-9"),
            [("crates/a/b.rs".to_string(), 7, 9)]
        );
        let py = "def f():\n    \"\"\"One.\n\n    two\n    \"\"\"\n";
        assert_eq!(
            docstrings(py),
            [
                (2, "One.".to_string()),
                (3, String::new()),
                (4, "    two".to_string()),
                (5, "    ".to_string())
            ]
        );
        assert_eq!(comment_lines("a.c", "int x; // y\n * z\nq\n").len(), 2);
    }

    #[test]
    fn tree_citation_gate_checks_a_tree() {
        let corpus = Corpus::in_memory([
            (
                "crates/a/src/lib.rs",
                "// see crates/a/src/lib.rs:2\nfn f() {}\n",
            ),
            ("scripts/x.sh", "# crates/a/src/lib.rs:9\n"),
        ]);
        let report = check(&corpus);
        assert_eq!(report.code, 1);
        assert_eq!(
            report.stderr,
            "tree-citation: FAIL -- 1 citation(s) of this tree name no such line:\n  - \
             scripts/x.sh:1: crates/a/src/lib.rs:9 -- line 9 is past the end of \
             `crates/a/src/lib.rs` (2 lines)\n  Re-point each at the line it means now; a \
             citation that cannot be kept true\n  names the symbol instead of the line.\n"
        );
        let clean = Corpus::in_memory([("crates/a/src/lib.rs", "fn f() {}\n")]);
        let report = check(&clean);
        assert_eq!(report.code, 1);
        assert!(report.stderr.contains("graded 0 citations"));
    }
}
