// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `prose-name`: a name this tree's tooling prose spells as code must be a name this tree carries,
//! and the upstream-family names its Rust prose cites are held as a set.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! prose_named_identifier_gate`. It is the port of the script of the same name, whose output it
//! gave byte for byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! A name this tree's tooling prose spells as code is a name this tree carries. Prose is a Python
//! file's comments and docstrings, a hash-comment file's `#` lines, and Markdown, text and the
//! atomic store whole; a code span is a backticked span holding one identifier (an UPPER_SNAKE
//! constant or a `name()` call, optionally `$`-sigilled or carrying `=value`). A name that resolves
//! nowhere is classified in [`ABSENT`] or fails, and the table is judged back: a row whose name now
//! resolves fails, a row's paths equal the files whose prose names it, and a foreign row names an
//! owner the tree really talks to. The upstream-family names the Rust prose cites and the tree does
//! not carry are held as the set [`UPSTREAM_UNCARRIED`].
//!
//! This file is a tracked file of the tree the gate reads, and a line of it that is no prose can
//! carry a name. So the names the gate holds absent (the keys of the absent table and the
//! uncarried upstream set) are written here with their first underscore doubled and read through
//! `spelled`: as written they match no name, and the verdict on the tree does not move because
//! this file exists. For the same reason no test here spells one of them whole.
//!
//! # Differences from the script
//!
//! 1. The files are the corpus's tracked files; the script splits `git ls-files` on whitespace,
//!    so a path with a space is two paths to it.
//! 2. A name is looked up among the words of each file's lines outside prose, less the files git
//!    reads as binary (a NUL in the first 8000 bytes); the script searches the files
//!    `git grep -l -I -F` gives for it. A `diff` attribute that makes a text file binary to git is
//!    not read here.
//! 3. A Python file the tokenizer refuses keeps none of its comments as prose; the script keeps
//!    the comments `tokenize` gave before it stopped.

use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::sync::LazyLock;

use wz_corpus::argparse::{Arg, Cli};
use wz_corpus::ast::K;
use wz_corpus::py::{basename, lstrip, strip, universal_newlines};
use wz_corpus::pyre::{self, Re};
use wz_corpus::{pyparse, pytok, Corpus, SourceFile};

use crate::gate::{prog, Context, Gate, Origin, Reads, Report};
use crate::text::{py_str, py_str_list, py_tuple};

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

static CODE_SPAN: LazyLock<Re> = LazyLock::new(|| Re::new(r"`([^`]{1,160})`", pyre::NONE));
static CONST: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^[A-Z][A-Z0-9]*(?:_[A-Z0-9]+)+$", pyre::NONE));
static CALL: LazyLock<Re> = LazyLock::new(|| Re::new(r"^([a-z_][a-z0-9_]{2,})\(\)$", pyre::NONE));
static BRACED: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^\$\{([A-Za-z_][A-Za-z0-9_]*)\}$", pyre::NONE));
static ASSIGNED: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^([A-Za-z_][A-Za-z0-9_]*)=\S*$", pyre::NONE));
/// The item a line of Rust at a module's level defines.
static DEFINITION: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^(?:pub(?:\([a-z]+\))?\s+)?(?:const|static|fn|struct|enum|type)\s+(\w+)",
        pyre::NONE,
    )
});
static SPACES: LazyLock<Re> = LazyLock::new(|| Re::new(r"\s+", pyre::NONE));

const ALL_PROSE_SUFFIX: [&str; 3] = [".md", ".txt", ".json"];
const CMAKE_NAMES: [&str; 1] = ["CMakeLists.txt"];
const CMAKE_SUFFIX: [&str; 1] = [".cmake"];
const HASH_SUFFIX: [&str; 5] = [".sh", ".yml", ".yaml", ".toml", ".cfg"];
const SLASH_SUFFIX: [&str; 5] = [".rs", ".c", ".h", ".cpp", ".hpp"];

/// The prose whose names are claims about this tree: its own tooling, by prefix and the
/// suffixes it is read under (none: every file under the prefix).
/// The Rust verifier (the gates' ports): a carrier of a name only where an item of a module defines
/// it, at the start of a line. Its fixtures and pinned data spell the names of the tree it reads in
/// code position, indented inside their literals, so a use there carries nothing; but a gate whose
/// script is retired keeps its constants here alone, and the prose naming one names a real thing.
const VERIFIER: &str = "tools/wz-verify/";

const TOOLING: [(&str, &[&str]); 5] = [
    ("scripts/", &[".py", ".sh"]),
    // The row tables (`scripts/lib/row_table.py`) keep the comments the legs of the non-default
    // tests gate and the census's off-axis rows carried when they were code, so their prose stays
    // tooling prose.
    ("scripts/lib/nondefault_test_legs.toml", &[]),
    ("scripts/lib/feature_surface_rows.toml", &[]),
    (".githooks/", &[]),
    (".github/", &[".yml", ".yaml"]),
];

const KINDS: [&str; 1] = ["foreign"];

/// A name the gate holds absent, as this file writes it: its first underscore doubled.
fn spelled(written: &str) -> String {
    written.replacen("__", "_", 1)
}

/// A row of the absent table: name (written as `spelled` reads it), kind, owner, and the files
/// whose prose names it.
type AbsentRow = (
    &'static str,
    &'static str,
    Option<&'static str>,
    &'static [&'static str],
);

// The Windows SDK's winnt.h names the headers of a PE image the Windows package reads; the SDK
// comes with the Visual Studio installation the package finds through vswhere.
const ABSENT: [AbsentRow; 8] = [
    (
        "ALGORITHM__MAP_BACKENDS",
        "foreign",
        Some("vendor/sce"),
        &["scripts/verify-codegen.sh"],
    ),
    (
        "IMAGE__DEBUG_DIRECTORY",
        "foreign",
        Some("vswhere"),
        &["scripts/lib/pico_windows_package.py"],
    ),
    (
        "IMAGE__FILE_HEADER",
        "foreign",
        Some("vswhere"),
        &["scripts/lib/pico_windows_package.py"],
    ),
    (
        "IMAGE__LOAD_CONFIG_DIRECTORY32",
        "foreign",
        Some("vswhere"),
        &["scripts/lib/pico_windows_package.py"],
    ),
    (
        "IMAGE__LOAD_CONFIG_DIRECTORY64",
        "foreign",
        Some("vswhere"),
        &["scripts/lib/pico_windows_package.py"],
    ),
    (
        "IMAGE__OPTIONAL_HEADER32",
        "foreign",
        Some("vswhere"),
        &["scripts/lib/pico_windows_package.py"],
    ),
    (
        "IMAGE__OPTIONAL_HEADER64",
        "foreign",
        Some("vswhere"),
        &["scripts/lib/pico_windows_package.py"],
    ),
    (
        "IMAGE__SECTION_HEADER",
        "foreign",
        Some("vswhere"),
        &["scripts/lib/pico_windows_package.py"],
    ),
];

const UPSTREAM_PREFIXES: [&str; 3] = ["Z_", "ZC_", "ZENOH_"];

/// The uncarried upstream set, each name written as `spelled` reads it.
const UPSTREAM_UNCARRIED: [&str; 9] = [
    "Z__CONFIG_MULTICAST_IPV4_ADDRESS_KEY",
    "Z__CONGESTION_CONTROL_DEFAULT",
    "Z__KEYEXPR_CANON_SUCCESS",
    "Z__LINK_CAP_FLOW_DATAGRAM",
    "Z__LINK_CAP_TRANSPORT_RAWETH",
    "Z__LINK_CAP_TRANSPORT_UNICAST",
    "Z__QUERY_TARGET_DEFAULT",
    "Z__SAMPLE_KIND_DEFAULT",
    "Z__SELECTOR_TIME",
];

/// One row of the absent table, read.
#[derive(Clone, Debug)]
struct Absent {
    kind: String,
    owner: Option<String>,
    paths: Vec<String>,
}

impl Absent {
    fn foreign(owner: &str, path: &str) -> Absent {
        Absent {
            kind: "foreign".to_string(),
            owner: Some(owner.to_string()),
            paths: vec![path.to_string()],
        }
    }
}

/// The absent table, by name.
type AbsentTable = BTreeMap<String, Absent>;

fn absent_table() -> AbsentTable {
    ABSENT
        .iter()
        .map(|(name, kind, owner, paths)| {
            (
                spelled(name),
                Absent {
                    kind: kind.to_string(),
                    owner: owner.map(str::to_string),
                    paths: paths.iter().map(|p| p.to_string()).collect(),
                },
            )
        })
        .collect()
}

fn upstream_uncarried() -> BTreeSet<String> {
    UPSTREAM_UNCARRIED.iter().map(|n| spelled(n)).collect()
}

fn is_tooling(rel: &str) -> bool {
    TOOLING.iter().any(|(prefix, suffixes)| {
        rel.starts_with(prefix)
            && (suffixes.is_empty() || suffixes.iter().any(|s| rel.ends_with(s)))
    })
}

/// `os.path.splitext(rel)[1]`.
fn extension(rel: &str) -> &str {
    let name = basename(rel);
    let Some(dot) = name.rfind('.') else {
        return "";
    };
    if name[..dot].chars().all(|c| c == '.') {
        return "";
    }
    &name[dot..]
}

/// The `#` comments plus the docstrings `ast` reports, by line.
fn python_prose(text: &str) -> BTreeSet<usize> {
    let mut lines = BTreeSet::new();
    if let Ok(comments) = pytok::comments(text) {
        lines.extend(comments.iter().map(|c| c.start.0 as usize));
    }
    let Ok(tree) = pyparse::parse(text) else {
        return lines;
    };
    for id in tree.walk(tree.root) {
        let body = match tree.kind(id) {
            K::Module { body } | K::FunctionDef { body, .. } | K::ClassDef { body, .. } => body,
            _ => continue,
        };
        let Some(&first) = body.first() else {
            continue;
        };
        let K::Expr(value) = tree.kind(first) else {
            continue;
        };
        if tree.const_str(*value).is_none() {
            continue;
        }
        if let Some(span) = tree.span(*value) {
            lines.extend(span.line as usize..=span.end_line.max(span.line) as usize);
        }
    }
    lines
}

fn hash_lines(body: &[&str]) -> BTreeSet<usize> {
    body.iter()
        .enumerate()
        .filter(|(_, line)| lstrip(line).starts_with('#'))
        .map(|(i, _)| i + 1)
        .collect()
}

/// Whether every line of a file is prose.
fn is_all_prose(rel: &str) -> bool {
    !CMAKE_NAMES.contains(&basename(rel)) && ALL_PROSE_SUFFIX.contains(&extension(rel))
}

/// The lines of a file that are prose, by its language.
fn prose_lines(rel: &str, text: &str) -> BTreeSet<usize> {
    let body: Vec<&str> = text.split('\n').collect();
    let suffix = extension(rel);
    if suffix == ".py" {
        return python_prose(text);
    }
    if CMAKE_NAMES.contains(&basename(rel)) || CMAKE_SUFFIX.contains(&suffix) {
        return hash_lines(&body);
    }
    if is_all_prose(rel) {
        return (1..=body.len()).collect();
    }
    if HASH_SUFFIX.contains(&suffix) || (rel.starts_with(".githooks/") && suffix.is_empty()) {
        return hash_lines(&body);
    }
    if SLASH_SUFFIX.contains(&suffix) {
        return body
            .iter()
            .enumerate()
            .filter(|(_, line)| {
                let line = lstrip(line);
                line.starts_with("//") || line.starts_with('*') || line.starts_with("/*")
            })
            .map(|(i, _)| i + 1)
            .collect();
    }
    BTreeSet::new()
}

/// The name a code span spells, or none when the span is a quotation.
fn span_name(span: &str) -> Option<String> {
    let collapsed = SPACES.sub_str(span, " ");
    let text = strip(&collapsed);
    let braced = BRACED.match_(text).map(|c| c.g(1).to_string());
    let text = match braced {
        Some(inner) => inner,
        None => text.strip_prefix('$').unwrap_or(text).to_string(),
    };
    let assigned = ASSIGNED.match_(&text).map(|c| c.g(1).to_string());
    let text = assigned.unwrap_or(text);
    if CONST.match_(&text).is_some() {
        return Some(text);
    }
    CALL.match_(&text).map(|call| call.g(1).to_string())
}

/// One file as the gate reads it: its lines and its prose lines.
struct Read {
    lines: Vec<String>,
    prose: BTreeSet<usize>,
}

/// `name -> files`.
type NameSites = BTreeMap<String, BTreeSet<String>>;

/// Whether git reads a file as binary: a NUL in its first 8000 bytes.
fn is_binary(bytes: &[u8]) -> bool {
    bytes[..bytes.len().min(8000)].contains(&0)
}

/// Whether `c` is a character of a word, as a pattern's `\w` reads one.
fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || (!c.is_ascii() && pyre::unicode_alnum(c))
}

/// Whether `rest`, what follows a name in a word, makes the word the name itself or a longer
/// identifier it heads.
fn heads(rest: &str) -> bool {
    let part = |part: &str| !part.is_empty() && part.bytes().all(|c| c.is_ascii_alphanumeric());
    match rest.strip_prefix('_') {
        Some(more) => more.split('_').all(part),
        None => rest.is_empty(),
    }
}

/// The files (by index) that carry each word outside prose, from one reading of each: thousands of
/// names are looked up, and a search of the files for each reads the tree as often.
struct Carriers {
    /// Of the files whose every use of a name carries it.
    used: BTreeMap<String, Vec<usize>>,
    /// Of the verifier's, where a definition alone does.
    defined: BTreeMap<String, Vec<usize>>,
}

impl Carriers {
    fn of(tree: &Tree) -> Carriers {
        let (mut used, mut defined) = (BTreeMap::new(), BTreeMap::new());
        for (i, file) in tree.corpus.files().iter().enumerate() {
            let rel = file.path();
            if !tree.searched(file) || is_all_prose(rel) {
                continue;
            }
            let read = tree.read(rel);
            let code = (1..)
                .zip(&read.lines)
                .filter(|(at, _)| !read.prose.contains(at))
                .map(|(_, line)| line.as_str());
            let (into, held): (_, HashSet<&str>) = if rel.starts_with(VERIFIER) {
                let name = |line| DEFINITION.match_(line).map(|d| d.g(1));
                (&mut defined, code.filter_map(name).collect())
            } else {
                let words = code.flat_map(|line| line.split(|c| !is_word(c)));
                (&mut used, words.filter(|word| !word.is_empty()).collect())
            };
            for word in held {
                match into.get_mut(word) {
                    None => drop(into.insert(word.to_string(), vec![i])),
                    Some(at) => at.push(i),
                }
            }
        }
        Carriers { used, defined }
    }

    /// The files that carry the identifier `name`, or a longer one it heads.
    fn of_name<'c>(&'c self, name: &'c str) -> impl Iterator<Item = usize> + 'c {
        self.used
            .range(name.to_string()..)
            .take_while(move |(word, _)| word.starts_with(name))
            .filter(move |(word, _)| heads(&word[name.len()..]))
            .chain(self.defined.get_key_value(name))
            .flat_map(|(_, at)| at.iter().copied())
    }
}

/// The tracked files, read once, split into prose lines and code lines.
struct Tree<'a> {
    corpus: &'a Corpus,
    /// The tree the gate guards: the files a name is searched in are those git reads as text. A
    /// fixture searches every file.
    real: bool,
    cache: RefCell<HashMap<String, Rc<Read>>>,
    carriers: OnceCell<Carriers>,
}

impl<'a> Tree<'a> {
    fn new(corpus: &'a Corpus, real: bool) -> Tree<'a> {
        Tree {
            corpus,
            real,
            cache: RefCell::new(HashMap::new()),
            carriers: OnceCell::new(),
        }
    }

    fn paths(&self) -> impl Iterator<Item = &str> {
        self.corpus.files().iter().map(SourceFile::path)
    }

    /// The text the script reads: none for a file that is not UTF-8.
    fn text(&self, rel: &str) -> String {
        self.corpus
            .file(rel)
            .and_then(|f| f.bytes().ok())
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .map(universal_newlines)
            .unwrap_or_default()
    }

    fn read(&self, rel: &str) -> Rc<Read> {
        if let Some(read) = self.cache.borrow().get(rel) {
            return Rc::clone(read);
        }
        let text = self.text(rel);
        let read = Rc::new(Read {
            lines: text.split('\n').map(str::to_string).collect(),
            prose: prose_lines(rel, &text),
        });
        self.cache
            .borrow_mut()
            .insert(rel.to_string(), Rc::clone(&read));
        read
    }

    /// Maximal runs of consecutive prose lines, joined back into text.
    fn prose_runs(&self, rel: &str) -> Vec<String> {
        let read = self.read(rel);
        let mut runs = Vec::new();
        let mut current: Vec<&str> = Vec::new();
        for (i, line) in read.lines.iter().enumerate() {
            if read.prose.contains(&(i + 1)) {
                current.push(line);
            } else if !current.is_empty() {
                runs.push(current.join("\n"));
                current.clear();
            }
        }
        if !current.is_empty() {
            runs.push(current.join("\n"));
        }
        runs
    }

    /// Adds to `out` the names `rel`'s prose spells as code that `keep` accepts.
    fn spans_of(&self, rel: &str, keep: impl Fn(&str) -> bool, out: &mut NameSites) {
        for run in self.prose_runs(rel) {
            for m in CODE_SPAN.finditer(&run) {
                if let Some(name) = span_name(m.g(1)).filter(|name| keep(name)) {
                    out.entry(name).or_default().insert(rel.to_string());
                }
            }
        }
    }

    /// `name -> the tooling files whose prose spells it as code`.
    fn named(&self) -> NameSites {
        let mut out = NameSites::new();
        for rel in self.paths().filter(|rel| is_tooling(rel)) {
            self.spans_of(rel, |_| true, &mut out);
        }
        out
    }

    /// `name -> the crates/** Rust files whose prose spells it as code`, of the upstream families.
    fn rust_named(&self) -> NameSites {
        let mut out = NameSites::new();
        let spells = |rel: &&str| {
            let text = self.text(rel);
            UPSTREAM_PREFIXES.iter().any(|p| text.contains(p))
        };
        for rel in self
            .paths()
            .filter(|rel| rel.starts_with("crates/") && rel.ends_with(".rs"))
            .filter(spells)
        {
            self.spans_of(
                rel,
                |name| UPSTREAM_PREFIXES.iter().any(|p| name.starts_with(p)),
                &mut out,
            );
        }
        out
    }

    /// Whether a name is searched for in `file`.
    fn searched(&self, file: &SourceFile) -> bool {
        !self.real || file.bytes().is_ok_and(|bytes| !is_binary(bytes))
    }

    /// Whether the name, or a longer identifier it heads, is on a line that resolves.
    fn carries(&self, name: &str) -> bool {
        if name.chars().all(is_word) {
            self.carriers().of_name(name).next().is_some()
        } else {
            !self.search(name).is_empty()
        }
    }

    /// Every file that carries the name outside prose.
    fn carrier_sites(&self, name: &str) -> BTreeSet<String> {
        if !name.chars().all(is_word) {
            return self.search(name);
        }
        let files = self.corpus.files();
        let at = self.carriers().of_name(name);
        at.map(|i| files[i].path().to_string()).collect()
    }

    fn carriers(&self) -> &Carriers {
        self.carriers.get_or_init(|| Carriers::of(self))
    }

    /// [`Tree::carrier_sites`] of any name, one that is no word included, by a search for it.
    fn search(&self, name: &str) -> BTreeSet<String> {
        let pattern = Re::new(
            &format!(r"\b{}(?:_[A-Za-z0-9]+)*\b", pyre::escape(name)),
            pyre::NONE,
        );
        let mut hits = BTreeSet::new();
        for rel in self.files_with(name) {
            let read = self.read(&rel);
            let on = |line: &str| match rel.starts_with(VERIFIER) {
                true => DEFINITION.match_(line).is_some_and(|d| d.g(1) == name),
                false => pattern.search(line).is_some(),
            };
            let mut lines = (1..).zip(&read.lines);
            if lines.any(|(at, line)| !read.prose.contains(&at) && on(line)) {
                hits.insert(rel);
            }
        }
        hits
    }

    /// Every file whose prose spells the name as a code span.
    fn prose_sites(&self, name: &str) -> BTreeSet<String> {
        let mut sites = NameSites::new();
        for rel in self.files_with(name) {
            self.spans_of(&rel, |n| n == name, &mut sites);
        }
        sites.remove(name).unwrap_or_default()
    }

    /// The files searched for a name whose text holds `needle`.
    fn files_with(&self, needle: &str) -> Vec<String> {
        let files = self.corpus.files().iter();
        files
            .filter(|file| self.searched(file) && self.text(file.path()).contains(needle))
            .map(|file| file.path().to_string())
            .collect()
    }
}

/// Where this tree ties `name` to `owner`, or none.
fn foreign_witness(tree: &Tree, name: &str, owner: &str) -> Option<String> {
    let carriers = tree.carrier_sites(owner);
    tree.prose_sites(name)
        .into_iter()
        .find(|site| carriers.contains(site))
        .map(|site| format!("`{site}` spells the name in prose and carries `{owner}`"))
}

/// The upstream-family axis: (findings, family size, uncarried size).
fn upstream_findings(tree: &Tree, pinned: &BTreeSet<String>) -> (Vec<String>, usize, usize) {
    let named = tree.rust_named();
    let mut findings = Vec::new();
    if named.is_empty() {
        findings.push(
            "no upstream-family name is spelled as code in any Rust prose. This tree reimplements \
             that API and its own comments cite it constantly, so an empty population is a broken \
             derivation, not a clean result"
                .to_string(),
        );
        return (findings, 0, 0);
    }
    for prefix in UPSTREAM_PREFIXES {
        let members: Vec<&String> = named.keys().filter(|n| n.starts_with(prefix)).collect();
        if !members.iter().any(|n| tree.carries(n)) {
            findings.push(format!(
                "prefix `{prefix}` has no CARRIED member among the {} name(s) our prose spells \
                 with it, so it names nothing this tree implements and is not an upstream family \
                 this axis can speak about -- drop it, or carry one",
                members.len()
            ));
        }
    }
    let uncarried: BTreeSet<&String> = named.keys().filter(|n| !tree.carries(n)).collect();
    for name in uncarried.iter().filter(|n| !pinned.contains(**n)) {
        let sites: Vec<&str> = named[*name].iter().take(2).map(String::as_str).collect();
        findings.push(format!(
            "{}: our prose cites upstream `{name}` and this tree does not carry it. Either provide \
             it, or stop naming it as ours. If it is deliberately absent, add it to \
             UPSTREAM_UNCARRIED in this commit so the set stays the record of what we do not \
             provide",
            sites.join(", ")
        ));
    }
    for name in pinned.iter().filter(|n| !uncarried.contains(n)) {
        findings.push(format!(
            "UPSTREAM_UNCARRIED pins `{name}` and it is no longer uncarried -- this tree now \
             provides it, or the sentence citing it went. Take it out of the set in the same \
             commit; a pin that outlives its reason is how a set becomes a list nobody reads"
        ));
    }
    let count = uncarried.len();
    (findings, named.len(), count)
}

/// The findings of one absent row, given the names tooling prose spells and those of them
/// nothing carries.
fn absent_findings(
    tree: &Tree,
    name: &str,
    row: &Absent,
    named: &NameSites,
    unresolved: &NameSites,
) -> Vec<String> {
    let mut findings = Vec::new();
    if !KINDS.contains(&row.kind.as_str()) {
        findings.push(format!(
            "ABSENT[{name}] declares kind `{}`, which is not one of {}. An unclassified row is a \
             FAIL, not a pass.",
            row.kind,
            py_tuple(&KINDS)
        ));
        return findings;
    }
    let Some(naming) = named.get(name) else {
        findings.push(format!(
            "ABSENT[{name}] is declared but no tooling prose spells that name any more. Drop the \
             row in the commit that dropped the sentence."
        ));
        return findings;
    };
    if !unresolved.contains_key(name) {
        findings.push(format!(
            "ABSENT[{name}] says this tree does not carry the name, and it now does. The row \
             outlived its reason -- drop it."
        ));
        return findings;
    }
    let pins: BTreeSet<&String> = row.paths.iter().collect();
    if pins != naming.iter().collect::<BTreeSet<_>>() {
        let pins: Vec<&String> = pins.into_iter().collect();
        let naming: Vec<&String> = naming.iter().collect();
        findings.push(format!(
            "ABSENT[{name}] pins {} and the prose naming it is {}. A second file picking up the \
             name is a new claim, not a covered one.",
            py_str_list(&pins),
            py_str_list(&naming)
        ));
    }
    if row.kind == "foreign" {
        match row.owner.as_deref().filter(|o| !o.is_empty()) {
            None => findings.push(format!(
                "ABSENT[{name}] is `foreign` and names no owner. A foreign name excuses itself by \
                 the foreigner this tree actually talks to."
            )),
            Some(owner) if !tree.carries(owner) => findings.push(format!(
                "ABSENT[{name}] is `foreign` to `{owner}`, and `{owner}` occurs nowhere in this \
                 tree outside prose. Then the tree does not talk to it and the row is prose about \
                 prose."
            )),
            Some(owner) if foreign_witness(tree, name, owner).is_none() => findings.push(format!(
                "ABSENT[{name}] is `foreign` to `{owner}` and nothing TIES them: no file and \
                     no cargo package holds both the prose that spells `{name}` and `{owner}` \
                     outside prose. `{owner}` being live somewhere is the foreigner existing, not \
                     this name belonging to it -- see `foreign_witness`."
            )),
            Some(_) => {}
        }
    }
    findings
}

/// The gate over `tree`, with the absent table and the upstream pin it runs under.
fn check_tree(tree: &Tree, absent: &AbsentTable, pinned: &BTreeSet<String>) -> Report {
    let mut report = Report::default();
    let named = tree.named();
    if named.is_empty() {
        report.code = 1;
        report.err(
            "prose-name gate FAIL: no code span in any tooling prose. An empty population agrees \
             with every rule here, so it is a floor and not a pass -- if the last one really went, \
             this gate goes in the same commit.",
        );
        return report;
    }
    let unresolved: NameSites = named
        .iter()
        .filter(|(name, _)| !tree.carries(name))
        .map(|(name, paths)| (name.clone(), paths.clone()))
        .collect();
    let mut findings = Vec::new();
    for (name, paths) in unresolved.iter().filter(|(n, _)| !absent.contains_key(*n)) {
        let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
        findings.push(format!(
            "{}: prose spells `{name}` as code and nothing in this tree carries that name. A \
             discarded design that survives as a name sends the next reader looking for it, or is \
             read as evidence that something is handled. Make the name real, describe what the \
             code actually does, or classify it in ABSENT.",
            paths.join(", ")
        ));
    }
    for (name, row) in absent {
        findings.extend(absent_findings(tree, name, row, &named, &unresolved));
    }
    for kind in KINDS {
        if !absent.values().any(|row| row.kind == kind) {
            findings.push(format!(
                "kind `{kind}` is declared and no row uses it. A kind nothing exercises is a way \
                 out that no case ever justified -- drop it in the commit that stops using it."
            ));
        }
    }
    let (upstream, family, uncarried) = upstream_findings(tree, pinned);
    findings.extend(upstream);
    if !findings.is_empty() {
        report.code = 1;
        for line in findings {
            report.err(format!("prose-name gate FAIL: {line}"));
        }
        return report;
    }
    report.out(format!(
        "prose-name: OK -- {} name(s) spelled as code in tooling prose; {} carried by this tree, \
         {} classified absent, all {} and each TIED to its owner by a file that holds both. Rust \
         prose cites {family} upstream-family name(s); {} carried, {uncarried} pinned as not \
         provided by this tree.",
        named.len(),
        named.len() - unresolved.len(),
        absent.len(),
        KINDS.join("/"),
        family - uncarried
    ));
    report
}

// ---- The selftest's fixtures ------------------------------------------------------------------

/// A fixture: its name, its files, and whether it must pass.
type Fixture = (&'static str, Vec<(&'static str, &'static str)>, bool);

const CLAIM: &str = r##""""A gate whose prose names `SELFTEST_ONLY_ALPHA`, which it does not have."""


def rule(line):
    return line.startswith("#")
"##;

const NAMES_RULE: &str = r##""""A gate whose prose names `rule()`."""


def rule(line):
    return line.startswith("#")
"##;

const SHELL_CLAIM: &str = concat!(
    "#!/usr/bin/env bash\n",
    "# The lane arms `WZ_SELFTEST_ONLY_REQUIRE=1` and turns a skip into a failure.\n",
    "echo hello\n",
);

const CMAKE_SHELL: &str = concat!(
    "#!/usr/bin/env bash\n",
    "# The build sizes its rings by `CONFIG_WZ_SELFTEST_ONLY_ROWS`.\n",
    "echo hello\n",
);

const UPSTREAM_MISSING: &str = concat!(
    "//! Upstream has `Z_SELFTEST_MISSING`; we do not.\n",
    "pub fn f() {}\n",
);

/// The fixtures, in the order the script runs them (sorted by name).
fn fixtures() -> Vec<Fixture> {
    let mut out: Vec<Fixture> = vec![
        ("claim", vec![("scripts/lib/g.py", CLAIM)], false),
        (
            "good",
            vec![(
                "scripts/lib/g.py",
                r##""""A gate whose prose names `SELFTEST_ONLY_BETA` and `rule()`.

The environment name `SELFTEST_ONLY_GAMMA` is carried by a value-position
string below, and `SELFTEST_ONLY_DELTA` only as the head of a longer one.
"""

import os

SELFTEST_ONLY_BETA = 1


def rule(line):
    if os.environ.get("SELFTEST_ONLY_GAMMA"):
        return SELFTEST_ONLY_DELTA_WIDE
    return line.startswith("#")


SELFTEST_ONLY_DELTA_WIDE = 2
"##,
            )],
            true,
        ),
        (
            "foreign-owner-absent",
            vec![(
                "scripts/lib/g.py",
                r##""""A gate whose prose names `SELFTEST_ONLY_GHOSTOWNED`, filed against an owner
this tree does not have. The owner is deliberately NOT written in a code span
anywhere: a span asserts the name exists, and its existing is the thing under
test -- spell it and this case reds as a dangling name instead, which is what
the pinned reason caught on the first run.
"""


def rule(line):
    return line.startswith("#")
"##,
            )],
            false,
        ),
        (
            "foreign-unwitnessed",
            vec![(
                "scripts/lib/g.py",
                r##""""A gate whose prose names `SELFTEST_ONLY_STRANDED` and files it against
`selftestowner` -- which really is live in this tree, in another file, and
never anywhere near this name.
"""


def rule(line):
    return line.startswith("#")
"##,
            )],
            false,
        ),
        (
            "foreign-witnessed-abroad",
            vec![
                (
                    "scripts/lib/g.py",
                    r##""""A gate whose prose names `SELFTEST_ONLY_LOADED`, opened through
`selftestloader`, which this file never spells in code.
"""


def rule(line):
    return line.startswith("#")
"##,
                ),
                (
                    "crates/z/src/lib.rs",
                    concat!(
                        "//! The loader opens each object with `SELFTEST_ONLY_LOADED`,\n",
                        "//! which is its flag and not ours.\n",
                        "\n",
                        "pub fn open() -> u8 {\n",
                        "    selftestloader::flag()\n",
                        "}\n",
                    ),
                ),
            ],
            true,
        ),
        (
            "ledger-rescue",
            vec![
                ("scripts/lib/g.py", CLAIM),
                (
                    "docs/.atomic/workspace.atomic.json",
                    concat!(
                        "{\"entry\": \"the round that removed `SELFTEST_ONLY_ALPHA` from ",
                        "the docstring\"}\n",
                    ),
                ),
            ],
            false,
        ),
        (
            "empty",
            vec![(
                "scripts/lib/g.py",
                r##""""A gate whose prose names nothing at all."""


def rule(line):
    return line.startswith("#")
"##,
            )],
            false,
        ),
        ("shell-claim", vec![("scripts/run.sh", SHELL_CLAIM)], false),
        (
            "shell-carried",
            vec![(
                "scripts/run.sh",
                concat!(
                    "#!/usr/bin/env bash\n",
                    "# The lane arms `WZ_SELFTEST_ONLY_REQUIRE=1` and turns a skip into a failure.\n",
                    "WZ_SELFTEST_ONLY_REQUIRE=1 echo hello\n",
                ),
            )],
            true,
        ),
        (
            "cmake-carried",
            vec![
                ("scripts/run.sh", CMAKE_SHELL),
                (
                    "deploy/n/CMakeLists.txt",
                    concat!(
                        "# The rows the image keeps.\n",
                        "list(APPEND env WZ_ROWS=${CONFIG_WZ_SELFTEST_ONLY_ROWS})\n",
                    ),
                ),
            ],
            true,
        ),
        (
            "cmake-comment-only",
            vec![
                ("scripts/run.sh", CMAKE_SHELL),
                (
                    "deploy/n/CMakeLists.txt",
                    concat!(
                        "# The rows the image keeps (CONFIG_WZ_SELFTEST_ONLY_ROWS).\n",
                        "list(APPEND env WZ_ROWS=4)\n",
                    ),
                ),
            ],
            false,
        ),
        (
            "md-does-not-rescue",
            vec![
                ("scripts/run.sh", SHELL_CLAIM),
                ("README.md", "`WZ_SELFTEST_ONLY_REQUIRE` is documented here.\n"),
            ],
            false,
        ),
        (
            "upstream-pinned",
            vec![("crates/y/src/lib.rs", UPSTREAM_MISSING)],
            true,
        ),
        (
            "upstream-unpinned",
            vec![("crates/y/src/lib.rs", UPSTREAM_MISSING)],
            false,
        ),
        ("upstream-pin-outlived", vec![], false),
        (
            "verifier-defined",
            vec![
                ("scripts/lib/g.py", PORTED_CLAIM),
                (
                    "tools/wz-verify/wz-verify/src/gates/g.rs",
                    "pub const SELFTEST_ONLY_PORTED: usize = 1;\n",
                ),
            ],
            true,
        ),
        (
            "verifier-use-only",
            vec![
                ("scripts/lib/g.py", PORTED_CLAIM),
                (
                    "tools/wz-verify/wz-verify/src/gates/g.rs",
                    concat!(
                        "const FIXTURE: &str = \"\n",
                        "    pub const SELFTEST_ONLY_PORTED: usize = 1;\n",
                        "\";\n",
                        "fn f() -> usize {\n",
                        "    SELFTEST_ONLY_PORTED\n",
                        "}\n",
                    ),
                ),
            ],
            false,
        ),
        ("upstream-empty", vec![("scripts/lib/g.py", NAMES_RULE)], false),
        (
            "out-of-scope-prose",
            vec![
                (
                    "crates/x/src/lib.rs",
                    concat!(
                        "//! Upstream calls this `AF_SELFTEST_ONLY`.\n",
                        "pub fn f() {}\n",
                    ),
                ),
                ("scripts/lib/g.py", NAMES_RULE),
            ],
            true,
        ),
    ];
    out.sort_by(|a, b| a.0.cmp(b.0));
    out
}

/// Prose naming a constant only a port of the verifier may define.
const PORTED_CLAIM: &str = r##""""A gate whose prose names `SELFTEST_ONLY_PORTED`, which its port keeps."""


def rule(line):
    return line.startswith("#")
"##;

/// Written into every fixture but the one about an empty upstream population.
const BASE_UPSTREAM: (&str, &str) = (
    "crates/base/src/lib.rs",
    concat!(
        "//! Ours mirrors upstream `Z_SELFTEST_CARRIED`, `ZC_SELFTEST_CARRIED`\n",
        "//! and `ZENOH_SELFTEST_CARRIED` -- one per declared prefix, because a\n",
        "//! prefix with no carried member is refused and a fixture that omits\n",
        "//! one would be testing that refusal instead of the axis.\n",
        "pub const Z_SELFTEST_CARRIED: u8 = 1;\n",
        "pub const ZC_SELFTEST_CARRIED: u8 = 2;\n",
        "pub const ZENOH_SELFTEST_CARRIED: u8 = 3;\n",
    ),
);

/// Written into every fixture but the one about an empty tooling population.
const BASE_TOOLING: (&str, &str) = (
    "scripts/lib/base.py",
    r##""""A gate whose prose names `rule()`, which it has, and `SELFTEST_ONLY_ABROAD`,
which it does not -- that one belongs to `selftestowner`, invoked below.

The absent name is here so every fixture EXERCISES the one kind, which the
kind vocabulary now requires: a kind no row uses fails, so a fixture set that
never files a row would be testing that failure instead of the case.
"""


def rule(line):
    return line.startswith("#") and selftestowner


selftestowner = 1
"##,
);

/// The upstream pin each fixture runs under; absent means the empty set.
fn fixture_pins(name: &str) -> BTreeSet<String> {
    match name {
        "upstream-pinned" => BTreeSet::from(["Z_SELFTEST_MISSING".to_string()]),
        "upstream-pin-outlived" => BTreeSet::from(["Z_SELFTEST_GHOST".to_string()]),
        _ => BTreeSet::new(),
    }
}

/// Which base a fixture must not get, because that empty population is the case.
fn fixture_no_base(name: &str) -> Option<&'static str> {
    match name {
        "upstream-empty" => Some("upstream"),
        "empty" => Some("tooling"),
        _ => None,
    }
}

/// The absent row a fixture runs with on top of the base row: name and owner, filed against
/// `scripts/lib/g.py`.
fn fixture_absent(name: &str) -> Option<(&'static str, &'static str)> {
    match name {
        "foreign-owner-absent" => Some(("SELFTEST_ONLY_GHOSTOWNED", "selftestnobody")),
        "foreign-unwitnessed" => Some(("SELFTEST_ONLY_STRANDED", "selftestowner")),
        "foreign-witnessed-abroad" => Some(("SELFTEST_ONLY_LOADED", "selftestloader")),
        _ => None,
    }
}

/// The sentence each red fixture is about.
const FIXTURE_REASON: [(&str, &str); 12] = [
    ("claim", "SELFTEST_ONLY_ALPHA"),
    ("cmake-comment-only", "CONFIG_WZ_SELFTEST_ONLY_ROWS"),
    ("empty", "no code span in any tooling prose"),
    ("ledger-rescue", "SELFTEST_ONLY_ALPHA"),
    ("md-does-not-rescue", "WZ_SELFTEST_ONLY_REQUIRE"),
    ("shell-claim", "WZ_SELFTEST_ONLY_REQUIRE"),
    ("upstream-empty", "no upstream-family name"),
    ("upstream-pin-outlived", "Z_SELFTEST_GHOST"),
    ("upstream-unpinned", "Z_SELFTEST_MISSING"),
    ("verifier-use-only", "SELFTEST_ONLY_PORTED"),
    (
        "foreign-owner-absent",
        "occurs nowhere in this tree outside prose",
    ),
    ("foreign-unwitnessed", "nothing TIES them"),
];

/// The gate run over one fixture's tree, under that fixture's absent table and pin.
fn run_fixture(name: &str, files: &[(&str, &str)]) -> Report {
    let omit = fixture_no_base(name);
    let mut absent = AbsentTable::new();
    if omit != Some("tooling") {
        absent.insert(
            "SELFTEST_ONLY_ABROAD".to_string(),
            Absent::foreign("selftestowner", "scripts/lib/base.py"),
        );
    }
    if let Some((row, owner)) = fixture_absent(name) {
        absent.insert(row.to_string(), Absent::foreign(owner, "scripts/lib/g.py"));
    }
    let mut all: Vec<(&str, &str)> = Vec::new();
    if omit != Some("upstream") {
        all.push(BASE_UPSTREAM);
    }
    if omit != Some("tooling") {
        all.push(BASE_TOOLING);
    }
    for &(rel, body) in files {
        all.retain(|(r, _)| *r != rel);
        all.push((rel, body));
    }
    let corpus = Corpus::in_memory(all);
    check_tree(&Tree::new(&corpus, false), &absent, &fixture_pins(name))
}

fn selftest() -> Report {
    let mut report = Report::default();
    let fixtures = fixtures();
    let reds: BTreeSet<&str> = fixtures
        .iter()
        .filter(|(_, _, want_pass)| !want_pass)
        .map(|(name, _, _)| *name)
        .collect();
    let reasons: BTreeMap<&str, &str> = FIXTURE_REASON.iter().copied().collect();
    for name in reds.iter().filter(|n| !reasons.contains_key(**n)) {
        report.err(format!(
            "prose-name selftest {name}: WRONG -- a fixture that must go RED pins no reason, so it \
             only asserts that SOMETHING failed"
        ));
        report.code = 1;
    }
    for name in reasons.keys().filter(|n| !reds.contains(**n)) {
        report.err(format!(
            "prose-name selftest {name}: WRONG -- a reason is pinned for a fixture that is not a \
             RED case (it passes, or it is gone)"
        ));
        report.code = 1;
    }
    for (name, files, want_pass) in &fixtures {
        let run = run_fixture(name, files);
        let mut ok = (run.code == 0) == *want_pass;
        let mut detail = String::new();
        if let Some(&why) = reasons.get(name).filter(|_| !*want_pass) {
            if !run.stderr.contains(why) {
                ok = false;
                detail = format!(" -- expected the finding about {}", py_str(why));
            }
        }
        report.out(format!(
            "prose-name selftest {name}: rc={} want={} {}{detail}",
            run.code,
            if *want_pass { "pass" } else { "fail" },
            if ok { "ok" } else { "WRONG" }
        ));
        if !ok {
            report.code = 1;
        }
    }
    report
}

/// The gate.
pub struct ProseNamedIdentifier;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &ProseNamedIdentifier;

const CLI: Cli = Cli::new(&[
    Arg::flag(&["--check"], "check").help("walk this tree"),
    Arg::flag(&["--selftest"], "selftest").help("drive fixtures"),
])
.description("prose-named identifier gate");

impl Gate for ProseNamedIdentifier {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify prose_named_identifier_gate")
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
            Ok(corpus) => check_tree(
                &Tree::new(corpus, true),
                &absent_table(),
                &upstream_uncarried(),
            ),
            Err(e) => Report::refused(format!("prose-name gate FAIL: {e}")),
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    fn cli(&self) -> Cli {
        CLI
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let prog = prog(self);
        let args = match CLI.parse(prog, argv) {
            Ok(args) => args,
            Err(stop) => return stop.into(),
        };
        if args.flag("check") == args.flag("selftest") {
            return CLI
                .error(prog, "pass exactly one of --check / --selftest")
                .into();
        }
        if args.flag("selftest") {
            return self.selftest(cx);
        }
        self.check(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "prose_named_identifier_gate");
    }

    fn fixture(name: &str) -> Vec<(&'static str, &'static str)> {
        fixtures()
            .into_iter()
            .find(|f| f.0 == name)
            .expect("a fixture of that name")
            .1
    }

    #[test]
    fn prose_named_identifier_gate_every_fixture_holds() {
        let report = selftest();
        assert_eq!(report.code, 0, "{}\n{}", report.stdout, report.stderr);
        assert_eq!(report.stdout.lines().count(), 19);
        assert!(report.stdout.lines().all(|l| l.ends_with(" ok")));
        assert!(report
            .stdout
            .starts_with("prose-name selftest claim: rc=1 want=fail ok\n"));
        assert!(report.stderr.is_empty());
    }

    #[test]
    fn prose_named_identifier_gate_a_claim_names_its_name() {
        let run = run_fixture("claim", &fixture("claim"));
        assert_eq!(run.code, 1);
        assert_eq!(
            run.stderr,
            concat!(
                "prose-name gate FAIL: scripts/lib/g.py: prose spells `SELFTEST_ONLY_ALPHA` as ",
                "code and nothing in this tree carries that name. A discarded design that ",
                "survives as a name sends the next reader looking for it, or is read as evidence ",
                "that something is handled. Make the name real, describe what the code actually ",
                "does, or classify it in ABSENT.\n",
            )
        );
    }

    #[test]
    fn prose_named_identifier_gate_a_clean_tree_says_what_it_counted() {
        let run = run_fixture("good", &fixture("good"));
        assert_eq!(run.code, 0, "{}", run.stderr);
        assert_eq!(
            run.stdout,
            concat!(
                "prose-name: OK -- 5 name(s) spelled as code in tooling prose; 4 carried by this ",
                "tree, 1 classified absent, all foreign and each TIED to its owner by a file ",
                "that holds both. Rust prose cites 3 upstream-family name(s); 3 carried, 0 ",
                "pinned as not provided by this tree.\n",
            )
        );
    }

    #[test]
    fn prose_named_identifier_gate_reads_a_span_as_a_name_or_a_quotation() {
        assert_eq!(span_name("WZ_X_REQUIRE=1").as_deref(), Some("WZ_X_REQUIRE"));
        assert_eq!(span_name("$WZ_X").as_deref(), Some("WZ_X"));
        assert_eq!(span_name("${WZ_X}").as_deref(), Some("WZ_X"));
        assert_eq!(span_name("rule()").as_deref(), Some("rule"));
        assert_eq!(span_name(" rule() ").as_deref(), Some("rule"));
        assert_eq!(span_name("SKIP"), None);
        assert_eq!(span_name("|| { x; }"), None);
        assert_eq!(span_name("WZ_\n  X"), None);
    }

    #[test]
    fn prose_named_identifier_gate_reads_prose_by_language() {
        let py = "\"\"\"Doc.\n\nmore\"\"\"\nx = 1  # note\n\ndef f():\n    \"\"\"One.\"\"\"\n";
        assert_eq!(
            python_prose(py).into_iter().collect::<Vec<_>>(),
            [1, 2, 3, 4, 7]
        );
        assert_eq!(
            prose_lines("deploy/x/CMakeLists.txt", "# a\nb\n")
                .into_iter()
                .collect::<Vec<_>>(),
            [1]
        );
        assert_eq!(prose_lines("a.md", "x\ny").len(), 2);
        assert_eq!(
            prose_lines(".githooks/pre-push", "# a\nb")
                .into_iter()
                .collect::<Vec<_>>(),
            [1]
        );
        assert_eq!(
            prose_lines("a.rs", "//! a\n  * b\nc")
                .into_iter()
                .collect::<Vec<_>>(),
            [1, 2]
        );
        assert!(prose_lines("a.bin", "# a").is_empty());
        assert_eq!(extension(".githooks/pre-push"), "");
        assert_eq!(extension("a/.hidden"), "");
        assert_eq!(extension("a/b.tar.gz"), ".gz");
        assert!(is_tooling(".githooks/pre-push"));
        assert!(is_tooling("scripts/x.sh"));
        assert!(!is_tooling("scripts/x.rs"));
    }

    #[test]
    fn prose_named_identifier_gate_writes_no_held_name_whole() {
        for (written, _, _, _) in ABSENT {
            assert!(written.contains("__"), "{written}");
            assert!(!spelled(written).contains("__"));
        }
        for written in UPSTREAM_UNCARRIED {
            assert!(written.contains("__"), "{written}");
        }
        assert_eq!(upstream_uncarried().len(), UPSTREAM_UNCARRIED.len());
        assert!(absent_table().keys().all(|k| !k.contains("__")));
    }

    #[test]
    fn prose_named_identifier_gate_looks_a_name_up_where_a_search_finds_it() {
        let corpus = Corpus::in_memory([
            ("a.sh", "X=1 WZ_ALPHA_BETA=2\n"),
            ("b.sh", "XWZ_ALPHA WZ_ALPHA__X WZ_ALPHAS WZ_ALPHA_\n"),
            ("c.bin", "WZ_ALPHA\u{0}\n"),
            ("d.sh", "sce-codegen run\n# WZ_GAMMA\n"),
            ("e.md", "WZ_GAMMA\n"),
            (
                "f.c",
                "int \u{e9}WZ_OMEGA; int WZ_OMEGA\u{e9}; f(\u{e9}, WZ_ALPHA);\n",
            ),
            (
                "tools/wz-verify/a.rs",
                "pub(crate) const WZ_DELTA: u8 = 1;\n    const WZ_ALPHA: u8 = 2;\nfn go() {}\n",
            ),
            (
                "tools/wz-verify/b.rs",
                "static WZ_DELTA_ONE: u8 = WZ_ALPHA;\n",
            ),
        ]);
        for (real, alpha) in [
            (true, vec!["a.sh", "f.c"]),
            (false, vec!["a.sh", "c.bin", "f.c"]),
        ] {
            let tree = Tree::new(&corpus, real);
            for (name, at) in [
                ("WZ_ALPHA", alpha),
                ("WZ_OMEGA", vec![]),
                ("WZ_GAMMA", vec![]),
                ("WZ_DELTA", vec!["tools/wz-verify/a.rs"]),
                ("go", vec!["tools/wz-verify/a.rs"]),
                ("sce-codegen", vec!["d.sh"]),
            ] {
                let at: BTreeSet<String> = at.into_iter().map(str::to_string).collect();
                assert_eq!(tree.carrier_sites(name), at, "{name}");
                assert_eq!(tree.search(name), at, "{name}");
                assert_eq!(tree.carries(name), !at.is_empty(), "{name}");
            }
        }
    }

    #[test]
    fn prose_named_identifier_gate_parses_its_flags_as_argparse_does() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let none = GATE.main(&cx, &[]);
        assert_eq!(none.code, 2);
        assert!(none
            .stderr
            .ends_with("error: pass exactly one of --check / --selftest\n"));
        let help = GATE.main(&cx, &["-h".to_string()]);
        assert_eq!(help.code, 0);
        assert!(help.stdout.contains("prose-named identifier gate"));
        assert!(help.stdout.contains("--check     walk this tree"));
    }
}
