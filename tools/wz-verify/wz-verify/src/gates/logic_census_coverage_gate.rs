// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `logic-census-coverage`: every crate is read by a slice of the logic census, or left out with a
//! reason; every file of a crate a slice reads is cited by a slice's rows, or left out with a
//! reason.
//!
//! `scripts/run-ci.sh` runs this gate as `scripts/wz-verify.sh logic_census_coverage_gate`, in
//! place of its script, and a landing is held to what main has of it ([`Gate::counts`]): a file
//! that comes with no row is refused before it is on main, where the check after it would only
//! say so. The script stays for the modules that import it (`completeness_gate`), until they are
//! ported.
//!
//! The port of `scripts/lib/logic_census_coverage_gate.py`, whose docstring states both levels
//! and their findings. Its output is that script's, byte for byte, on a tree where the two
//! readers agree.
//!
//! Deliberate differences:
//!
//! 1. The crate and file populations are the corpus's: the tracked files and the untracked ones
//!    git does not ignore, where the Python asks `git ls-files` (tracked only). An untracked
//!    `crates/x/Cargo.toml` is a crate here and not there.
//! 2. A failing selftest expectation prints its values in this port's rendering, which matches
//!    Python's `repr` for the lists, strings and booleans the cases compare, and for a set prints
//!    its items sorted where Python's order follows the string hash.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use wz_corpus::argparse::{Arg, Cli, Group};
use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

use crate::counts::Parts;
use crate::gate::{prog, Context, Found, Gate, Origin, Reads, Report, Tallies, Tally};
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

const CENSUS_DIR: &str = "docs/zenoh-logic-as-sce-kinds";
const TABLE: &str = "docs/zenoh-logic-as-sce-kinds/crates.md";
const FILE_TABLE: &str = "docs/zenoh-logic-as-sce-kinds/files.md";

const EXCLUSION_KINDS: [&str; 7] = [
    "test",
    "build",
    "binding",
    "example",
    "analyzer",
    "measurement",
    "facade",
];
const FILE_EXCLUSION_KINDS: [&str; 3] = ["test", "generated", "scope"];

static ROW: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^\|\s*`([^`]+)`\s*\|\s*([^|]*?)\s*\|\s*([^|]*?)\s*\|\s*$",
        pyre::NONE,
    )
});
static SLICE: LazyLock<Re> = LazyLock::new(|| Re::new(r"^S[0-9]+$", pyre::NONE));
/// `doc_rows.ROW_ID_LINE`: a table line led by a row's id, a legacy one or a name (lowercase
/// words joined by `-`), which `scripts/lib/doc_rows.py` holds for every reader of a row's id.
static TABLE_ROW_LINE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^\|\s*([0-9A-Z][0-9A-Za-z.-]*|[a-z][a-z0-9]*(?:-[a-z0-9]+)*)\s*\|",
        pyre::NONE,
    )
});
static FILE_PATH: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^crates/([^/]+)/src/(.+\.rs)$", pyre::NONE));
static DIR_CITE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"crates/([^/`\s]+)/src/((?:[^/`\s:,]+/)*)(?=[`\s,;)]|$)",
        pyre::NONE,
    )
});
static SLICE_NAME: LazyLock<Re> = LazyLock::new(|| Re::new(r"\bS[0-9]+\b", pyre::NONE));

/// A row of a table: (crate or path, where, reason).
type Row = (String, String, String);

/// The rows of a table, and the lines that start like a row and do not read as one.
pub fn parse_table(text: &str) -> (Vec<Row>, Vec<String>) {
    let mut rows = Vec::new();
    let mut bad = Vec::new();
    for line in py::splitlines(text) {
        if !line.starts_with("| `") {
            continue;
        }
        match ROW.match_(line) {
            None => {
                let cut: String = py::strip(line).chars().take(120).collect();
                bad.push(format!(
                    "row not read as `| crate | where | reason |`: {cut}"
                ));
            }
            Some(m) => rows.push((m.g(1).to_string(), m.g(2).to_string(), m.g(3).to_string())),
        }
    }
    (rows, bad)
}

/// The slices a `where` cell names, stripped and non-empty.
fn slices_of(where_: &str) -> Vec<&str> {
    where_
        .split(',')
        .map(py::strip)
        .filter(|s| !s.is_empty())
        .collect()
}

/// The crate level's findings.
pub fn findings(
    rows: &[Row],
    crates: &BTreeSet<String>,
    slice_text: &BTreeMap<String, String>,
) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    for (crate_, _, _) in rows {
        *seen.entry(crate_).or_default() += 1;
    }
    for crate_ in crates {
        if !seen.contains_key(crate_.as_str()) {
            out.push(format!(
                "`{crate_}` has no row: name the slice that reads it, or exclude it with a kind and a reason"
            ));
        }
    }
    for (crate_, n) in &seen {
        if *n > 1 {
            out.push(format!("`{crate_}` has {n} rows; give it one"));
        }
        if !crates.contains(*crate_) {
            out.push(format!(
                "`{crate_}` has a row but `crates/{crate_}/Cargo.toml` is not tracked"
            ));
        }
    }
    for (crate_, where_, reason) in rows {
        if let Some(kind) = where_.strip_prefix("excluded:") {
            let kind = py::strip(kind);
            if !EXCLUSION_KINDS.contains(&kind) {
                out.push(format!(
                    "`{crate_}`: exclusion kind `{kind}` is not one of {}",
                    EXCLUSION_KINDS.join(", ")
                ));
            }
            if reason.is_empty() {
                out.push(format!("`{crate_}`: excluded without a reason"));
            }
            continue;
        }
        let slices = slices_of(where_);
        if slices.is_empty() {
            out.push(format!("`{crate_}`: names no slice and is not excluded"));
        }
        for s in slices {
            if SLICE.match_(s).is_none() {
                out.push(format!(
                    "`{crate_}`: `{s}` is not a slice name (`S<n>`) or `excluded: <kind>`"
                ));
                continue;
            }
            match slice_text.get(s) {
                None => out.push(format!(
                    "`{crate_}`: slice {s} has no file {CENSUS_DIR}/{s}.md"
                )),
                Some(text)
                    if !text.contains(&format!("crates/{crate_}/"))
                        && !text.contains(&format!("`{crate_}`")) =>
                {
                    out.push(format!(
                        "`{crate_}`: slice {s} never names it (as `crates/{crate_}/` or `{crate_}` in code)"
                    ))
                }
                Some(_) => {}
            }
        }
    }
    out
}

/// The crates among manifest paths: the directory of each `crates/<dir>/Cargo.toml`.
pub fn crate_dirs<'a>(paths: impl IntoIterator<Item = &'a str>) -> BTreeSet<String> {
    paths
        .into_iter()
        .filter_map(|path| {
            let parts: Vec<&str> = path.split('/').collect();
            (parts.len() == 3 && parts[0] == "crates" && parts[2] == "Cargo.toml")
                .then(|| parts[1].to_string())
        })
        .collect()
}

/// Only the table rows of each slice, joined.
pub fn slice_rows(slice_text: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    slice_text
        .iter()
        .map(|(s, t)| {
            let rows: Vec<&str> = py::splitlines(t)
                .into_iter()
                .filter(|line| TABLE_ROW_LINE.match_(line).is_some())
                .collect();
            (s.clone(), rows.join("\n"))
        })
        .collect()
}

/// An id two rows of one slice carry, which a citation of the row cannot tell apart.
pub fn duplicate_row_ids(slice_text: &BTreeMap<String, String>) -> Vec<Found> {
    let mut out = Vec::new();
    for (s, text) in slice_text {
        let mut lines: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        for (n, line) in py::splitlines(text).into_iter().enumerate() {
            if let Some(m) = TABLE_ROW_LINE.match_(line) {
                lines.entry(m.g(1)).or_default().push(n + 1);
            }
        }
        for (row_id, at) in lines {
            if at.len() > 1 {
                let at: Vec<String> = at.iter().map(usize::to_string).collect();
                let text = format!(
                    "slice {s}: row id {row_id} is carried by {} rows (lines {}); keep it on the \
                     row its citations mean and give the others names",
                    at.len(),
                    at.join(", ")
                );
                let key = format!("slice {s}: row id {row_id}");
                out.push(Found { key, text });
            }
        }
    }
    out
}

fn split_path(path: &str) -> Option<(String, String)> {
    FILE_PATH
        .match_(path)
        .map(|m| (m.g(1).to_string(), m.g(2).to_string()))
}

pub fn is_test_named(rel: &str) -> bool {
    let leaf = rel.rsplit('/').next().unwrap_or(rel);
    matches!(leaf, "tests.rs" | "test.rs")
        || leaf.ends_with("_tests.rs")
        || leaf.ends_with("_test.rs")
        || format!("/{rel}").contains("/tests/")
}

/// Whether a slice's rows name `crates/<crate>/src/<rel>`.
pub fn rows_name_file(rows: &str, crate_: &str, rel: &str) -> bool {
    if rows.contains(&format!("crates/{crate_}/src/{rel}")) {
        return true;
    }
    if DIR_CITE
        .finditer(rows)
        .iter()
        .any(|m| m.g(1) == crate_ && rel.starts_with(m.g(2)))
    {
        return true;
    }
    let parts: Vec<&str> = rel.split('/').collect();
    for i in 0..parts.len() {
        let tail = parts[i..].join("/");
        if i == parts.len() - 1 && tail == "mod.rs" && parts.len() > 1 {
            continue;
        }
        let pattern = format!(r"(?<![\w.-]){}(?=[`:,;\s)]|$)", pyre::escape(&tail));
        if Re::new(&pattern, pyre::NONE).is_match(rows) {
            return true;
        }
    }
    false
}

/// The file level's findings.
pub fn file_findings(
    file_rows: &[Row],
    files: &[String],
    crate_rows: &[Row],
    rows_of: &BTreeMap<String, String>,
    slice_text: &BTreeMap<String, String>,
) -> Vec<String> {
    let mut out = Vec::new();
    let crate_slices: BTreeMap<&str, BTreeSet<&str>> = crate_rows
        .iter()
        .filter(|(_, w, _)| !w.starts_with("excluded:"))
        .map(|(c, w, _)| (c.as_str(), w.split(',').map(py::strip).collect()))
        .collect();
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    for (path, _, _) in file_rows {
        *seen.entry(path).or_default() += 1;
    }
    let population: BTreeSet<&str> = files.iter().map(String::as_str).collect();
    for path in files {
        if !seen.contains_key(path.as_str()) {
            out.push(format!(
                "`{path}` has no row in files.md: name the slice whose rows cite it, or exclude it with a kind and a reason"
            ));
        }
    }
    for (path, n) in &seen {
        if *n > 1 {
            out.push(format!("`{path}` has {n} rows in files.md; give it one"));
        }
        if !population.contains(path) {
            out.push(format!(
                "`{path}` has a row in files.md but is not a tracked file of a crate a slice reads"
            ));
        }
    }
    for (path, where_, reason) in file_rows {
        if !population.contains(path.as_str()) {
            continue;
        }
        let Some((crate_, rel)) = split_path(path) else {
            continue;
        };
        if let Some(kind) = where_.strip_prefix("excluded:") {
            let kind = py::strip(kind);
            if !FILE_EXCLUSION_KINDS.contains(&kind) {
                out.push(format!(
                    "`{path}`: exclusion kind `{kind}` is not one of {}",
                    FILE_EXCLUSION_KINDS.join(", ")
                ));
            }
            if reason.is_empty() {
                out.push(format!("`{path}`: excluded without a reason"));
            }
            if kind == "scope" {
                let named: Vec<String> = SLICE_NAME
                    .finditer(reason)
                    .iter()
                    .map(|m| m.whole().to_string())
                    .collect();
                let file = rel.rsplit('/').next().unwrap_or(&rel);
                let leaf = &file[..file.len() - 3];
                if named.is_empty()
                    || !named
                        .iter()
                        .any(|s| slice_text.get(s).is_some_and(|t| t.contains(leaf)))
                {
                    out.push(format!(
                        "`{path}`: a `scope` exclusion names the slice whose scope paragraph leaves the file out, and that slice names it"
                    ));
                }
            }
            continue;
        }
        let slices = slices_of(where_);
        if slices.is_empty() {
            out.push(format!("`{path}`: names no slice and is not excluded"));
        }
        for s in slices {
            if SLICE.match_(s).is_none() {
                out.push(format!(
                    "`{path}`: `{s}` is not a slice name or `excluded: <kind>`"
                ));
            } else if !crate_slices
                .get(crate_.as_str())
                .is_some_and(|set| set.contains(s))
            {
                out.push(format!(
                    "`{path}`: slice {s} is not one crates.md names for `{crate_}`"
                ));
            } else if !rows_name_file(rows_of.get(s).map_or("", String::as_str), &crate_, &rel) {
                out.push(format!(
                    "`{path}`: no row of slice {s} cites it (by path, a cited directory, or its path below src/)"
                ));
            }
        }
    }
    out
}

/// What is placed, counted.
pub struct Counts {
    pub crates: usize,
    pub crates_excluded: usize,
    pub files: usize,
    pub files_excluded: usize,
}

/// The text of a file of the tree, as `read_text` gives it.
fn read(corpus: &Corpus, path: &str) -> Result<Option<String>, String> {
    corpus
        .text(path)
        .map(|t| t.map(py::universal_newlines))
        .map_err(|e| e.to_string())
}

/// The words of each finding.
fn texts(found: Vec<Found>) -> Vec<String> {
    found.into_iter().map(|f| f.text).collect()
}

/// Findings whose words no unrelated edit moves, so each is what it is about.
fn as_said(said: Vec<String>) -> impl Iterator<Item = Found> {
    said.into_iter().map(|text| Found {
        key: text.clone(),
        text,
    })
}

/// Every finding of both levels and the counts; `Err` is the subject lost (or the tree unread).
pub fn coverage(corpus: &Corpus) -> Result<(Vec<String>, Counts), String> {
    graded(corpus).map(|(found, counts)| (texts(found), counts))
}

/// What decides every finding: which crates and which of their files there are, and the census.
fn subject(corpus: &Corpus) -> Result<String, String> {
    let mut said = String::new();
    for (path, _) in corpus.entries_in(&["crates/*/Cargo.toml", "crates/*/src/**/*.rs"]) {
        said.push_str(&format!("{path}\n"));
    }
    for (path, _) in corpus.entries_in(&[format!("{CENSUS_DIR}/*.md")]) {
        let oid = corpus.oid(path).map_err(|e| e.to_string())?;
        said.push_str(&format!("{path} {}\n", oid.unwrap_or_default()));
    }
    Ok(said)
}

/// What a tree leaves outside the census, by what each finding is about. Read again only where a
/// crate or a file of one came or went, or the census moved: what a source says decides none of it.
fn outside_the_census(corpus: &Corpus, parts: &Parts) -> Result<Tally, String> {
    let asked = [(CENSUS_DIR.to_string(), subject(corpus)?)];
    let read = |_: &str, _: &String| {
        let keys = |(found, _): (Vec<Found>, Counts)| found.into_iter().map(|f| f.key).collect();
        Some(graded(corpus).map(keys))
    };
    let told: Vec<(String, Result<Vec<String>, String>)> =
        parts.of_each(&asked, |subject| Some(subject.clone()), read);
    let mut held = BTreeMap::new();
    for (_, found) in told {
        for key in found? {
            *held.entry(key).or_default() += 1;
        }
    }
    Ok(Tally {
        held,
        repair: format!(
            "give the file a row of a slice that cites it and one row in {FILE_TABLE}, the crate \
             one in {TABLE}, or take out the row of what is gone; the header of each table says \
             what a row holds"
        ),
        ..Tally::default()
    })
}

fn graded(corpus: &Corpus) -> Result<(Vec<Found>, Counts), String> {
    let Some(table) = read(corpus, TABLE)? else {
        return Err(format!("{TABLE} is missing"));
    };
    let (rows, bad) = parse_table(&table);
    let manifests = corpus.entries_in(&["crates/*/Cargo.toml"]);
    let crates = crate_dirs(manifests.map(|(path, _)| path.as_str()));
    if rows.is_empty() || crates.is_empty() {
        return Err(format!(
            "read {} row(s) and {} tracked crate(s); the gate lost its subject and must not pass over an empty population",
            rows.len(),
            crates.len()
        ));
    }
    let mut slice_text = BTreeMap::new();
    let prefix = format!("{CENSUS_DIR}/");
    for (path, _) in corpus.entries_in(&[format!("{prefix}S*.md")]) {
        let Some(name) = path.strip_prefix(&prefix) else {
            continue;
        };
        if name.contains('/') || !name.starts_with('S') || !name.ends_with(".md") {
            continue;
        }
        if let Some(text) = read(corpus, path)? {
            slice_text.insert(name[..name.len() - 3].to_string(), text);
        }
    }
    let mut found: Vec<Found> = as_said(bad).collect();
    found.extend(as_said(findings(&rows, &crates, &slice_text)));
    found.extend(duplicate_row_ids(&slice_text));
    let mut file_rows = Vec::new();
    let mut files = Vec::new();
    match read(corpus, FILE_TABLE)? {
        None => found.extend(as_said(vec![format!("{FILE_TABLE} is missing")])),
        Some(text) => {
            let (parsed, file_bad) = parse_table(&text);
            file_rows = parsed;
            let read_crates: Vec<&str> = rows
                .iter()
                .filter(|(_, w, _)| !w.starts_with("excluded:"))
                .map(|(c, _, _)| c.as_str())
                .collect();
            let mut listed: Vec<String> = corpus
                .entries_in(&["crates/*/src/**/*.rs"])
                .map(|(path, _)| path)
                .filter(|p| {
                    p.ends_with(".rs")
                        && read_crates
                            .iter()
                            .any(|c| p.starts_with(&format!("crates/{c}/src/")))
                })
                .cloned()
                .collect();
            listed.sort();
            files = listed;
            if file_rows.is_empty() || files.is_empty() {
                return Err(format!(
                    "read {} file row(s) and {} tracked file(s); the gate lost its subject and must not pass over an empty population",
                    file_rows.len(),
                    files.len()
                ));
            }
            found.extend(as_said(file_bad));
            found.extend(as_said(file_findings(
                &file_rows,
                &files,
                &rows,
                &slice_rows(&slice_text),
                &slice_text,
            )));
        }
    }
    let counts = Counts {
        crates: crates.len(),
        crates_excluded: rows
            .iter()
            .filter(|(_, w, _)| w.starts_with("excluded:"))
            .count(),
        files: files.len(),
        files_excluded: file_rows
            .iter()
            .filter(|(_, w, _)| w.starts_with("excluded:"))
            .count(),
    };
    Ok((found, counts))
}

const TABLE_SAMPLE: &str = "| Crate | Where | Reason |
|---|---|---|
| `alpha` | S1, S2 | |
| `beta` | excluded: test | Helpers for alpha's tests. |
| `gamma` | excluded: test | |
| `delta` | excluded: whim | Because. |
| `eps` | S3 | |
| `zeta` | S9 | |
| `eta` | sometimes | |
| `alpha` | S1 | |
| `ghost` | S1 | |
| `theta | S1 | |
";

fn py_bool(b: bool) -> String {
    if b { "True" } else { "False" }.to_string()
}

fn set_repr(set: &BTreeSet<String>) -> String {
    if set.is_empty() {
        return "set()".to_string();
    }
    let items: Vec<String> = set.iter().map(|s| py_str(s)).collect();
    format!("{{{}}}", items.join(", "))
}

fn row_tuple(path: &str, where_: &str, reason: &str) -> Row {
    (path.to_string(), where_.to_string(), reason.to_string())
}

/// Each selftest expectation, in its order: (name, held, got's repr, want's repr).
fn expectations() -> Vec<(&'static str, bool, String, String)> {
    let mut out = Vec::new();
    let mut expect = |name: &'static str, got: String, want: String| {
        out.push((name, got == want, got, want));
    };
    let b = |v: bool| py_bool(v);
    let (rows, bad) = parse_table(TABLE_SAMPLE);
    let first: Vec<&str> = rows.iter().take(2).map(|r| r.0.as_str()).collect();
    expect(
        "the header and rule lines are not rows",
        py_str_list(&first),
        py_str_list(&["alpha", "beta"]),
    );
    expect(
        "a row whose crate cell is not closed is a finding, not dropped",
        b(bad.len() == 1 && bad[0].contains("theta")),
        b(true),
    );
    let crates: BTreeSet<String> = [
        "alpha", "beta", "gamma", "delta", "eps", "zeta", "eta", "iota",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let slices: BTreeMap<String, String> = [
        ("S1", "reads `alpha` and `ghost`"),
        ("S2", "scope: crates/alpha/src/"),
        ("S3", "reads nothing named"),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    let got = findings(&rows, &crates, &slices);
    let has = |fragment: &str| b(got.iter().any(|f| f.contains(fragment)));
    expect(
        "a tracked crate with no row is a finding",
        has("`iota` has no row"),
        b(true),
    );
    expect(
        "a crate with two rows is a finding",
        has("`alpha` has 2 rows"),
        b(true),
    );
    expect(
        "a row for an untracked crate is a finding",
        has("`ghost` has a row but `crates/ghost/Cargo.toml` is not tracked"),
        b(true),
    );
    expect(
        "a slice naming the crate in code passes",
        has("`alpha`: slice S1"),
        b(false),
    );
    expect(
        "a slice naming the crate by path passes",
        has("`alpha`: slice S2"),
        b(false),
    );
    expect(
        "a slice that never names its crate is a finding",
        has("`eps`: slice S3 never"),
        b(true),
    );
    expect(
        "a slice with no file is a finding",
        has("`zeta`: slice S9 has no file"),
        b(true),
    );
    expect(
        "an exclusion without a reason is a finding",
        has("`gamma`: excluded without"),
        b(true),
    );
    expect(
        "an exclusion with a reason passes",
        b(got.iter().any(|f| f.starts_with("`beta`"))),
        b(false),
    );
    expect(
        "an unknown exclusion kind is a finding",
        has("`delta`: exclusion kind `whim`"),
        b(true),
    );
    expect(
        "a where that is neither slice nor exclusion is a finding",
        has("`eta`: `sometimes` is not a slice name"),
        b(true),
    );
    let prefix_slices: BTreeMap<String, String> =
        [("S1".to_string(), "reads `abc` and crates/abc/".to_string())].into();
    expect(
        "a crate name that is a prefix of another is not taken for it",
        b(!findings(
            &[row_tuple("ab", "S1", "")],
            &["ab".to_string()].into(),
            &prefix_slices,
        )
        .is_empty()),
        b(true),
    );
    expect(
        "a crate is a directory of crates/ holding a manifest",
        set_repr(&crate_dirs([
            "crates/alpha/Cargo.toml",
            "crates/beta/Cargo.toml",
        ])),
        set_repr(&["alpha".to_string(), "beta".to_string()].into()),
    );
    expect(
        "a manifest nested in a crate's directory is that crate's, not a crate",
        set_repr(&crate_dirs([
            "crates/alpha/Cargo.toml",
            "crates/alpha/fuzz-one/Cargo.toml",
            "crates/alpha/a/b/Cargo.toml",
        ])),
        set_repr(&["alpha".to_string()].into()),
    );
    let empty = parse_table("| Crate | Where | Reason |\n|---|---|---|\n").0;
    expect(
        "an empty table reads as no rows, which the check refuses",
        if empty.is_empty() {
            "[]".to_string()
        } else {
            format!("{} rows", empty.len())
        },
        "[]".to_string(),
    );

    let slice_docs: BTreeMap<String, String> = [
        (
            "S1",
            "Scope: `crates/alpha/src/` whole.\n\n| # | R | Where |\n|---|---|---|\n\
             | 1 | x | `crates/alpha/src/full.rs:10` |\n\
             | 2 | y | `crates/alpha/src/deep/` |\n\
             | 3 | z | `lib.rs:20`, `rt/short.rs:5` |\n",
        ),
        (
            "S2",
            "Left out: `quiet.rs` (fixtures only).\n\n| 1 | w | `crates/beta/src/b.rs:1` |\n",
        ),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    let rows_of = slice_rows(&slice_docs);
    let s1 = rows_of["S1"].as_str();
    expect(
        "a scope paragraph is not a row",
        b(s1.contains("whole")),
        b(false),
    );
    expect(
        "a full path is a citation",
        b(rows_name_file(s1, "alpha", "full.rs")),
        b(true),
    );
    expect(
        "a cited directory covers a file below it",
        b(rows_name_file(s1, "alpha", "deep/inner/f.rs")),
        b(true),
    );
    expect(
        "a path tail is a citation",
        b(rows_name_file(s1, "alpha", "a/rt/short.rs")),
        b(true),
    );
    expect(
        "a crate root by its short name is a citation",
        b(rows_name_file(s1, "alpha", "lib.rs")),
        b(true),
    );
    expect(
        "a name that only contains a cited one is not cited",
        b(rows_name_file(s1, "alpha", "unfull.rs")),
        b(false),
    );
    expect(
        "a whole src/ named in a scope paragraph covers nothing",
        b(rows_name_file(s1, "alpha", "other.rs")),
        b(false),
    );
    expect(
        "a bare mod.rs tail does not cite a module's mod.rs",
        b(rows_name_file(
            "| 1 | m | `mod.rs:3` |",
            "alpha",
            "x/mod.rs",
        )),
        b(false),
    );
    let named: Vec<String> = ["a_tests.rs", "tests.rs", "t/tests/x.rs", "attest.rs"]
        .iter()
        .map(|r| b(is_test_named(r)))
        .collect();
    expect(
        "a test-named file is recognised",
        format!("[{}]", named.join(", ")),
        "[True, True, True, False]".to_string(),
    );
    let crate_rows = vec![row_tuple("alpha", "S1", ""), row_tuple("beta", "S2", "")];
    let files: Vec<String> = [
        "crates/alpha/src/full.rs",
        "crates/alpha/src/lib.rs",
        "crates/alpha/src/other.rs",
        "crates/alpha/src/twice.rs",
        "crates/beta/src/b.rs",
        "crates/beta/src/quiet.rs",
        "crates/beta/src/loud.rs",
        "crates/beta/src/bare.rs",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let file_rows = vec![
        row_tuple("crates/alpha/src/full.rs", "S1", ""),
        row_tuple("crates/alpha/src/lib.rs", "S2", ""),
        row_tuple("crates/alpha/src/other.rs", "S1", ""),
        row_tuple("crates/alpha/src/twice.rs", "excluded: test", "x"),
        row_tuple("crates/alpha/src/twice.rs", "excluded: test", "x"),
        row_tuple("crates/beta/src/b.rs", "S2", ""),
        row_tuple(
            "crates/beta/src/quiet.rs",
            "excluded: scope",
            "S2 leaves it out",
        ),
        row_tuple(
            "crates/beta/src/loud.rs",
            "excluded: scope",
            "S2 leaves it out",
        ),
        row_tuple("crates/beta/src/gone.rs", "S2", ""),
    ];
    let got = file_findings(&file_rows, &files, &crate_rows, &rows_of, &slice_docs);
    let fhas = |fragment: &str| b(got.iter().any(|f| f.contains(fragment)));
    expect(
        "a file with no row is a finding",
        fhas("`crates/beta/src/bare.rs` has no row"),
        b(true),
    );
    expect(
        "a file with two rows is a finding",
        fhas("`crates/alpha/src/twice.rs` has 2 rows"),
        b(true),
    );
    expect(
        "a row for a file outside the population is a finding",
        fhas("`crates/beta/src/gone.rs` has a row in files.md but"),
        b(true),
    );
    expect(
        "a slice crates.md does not name for the crate is a finding",
        fhas("`crates/alpha/src/lib.rs`: slice S2 is not one"),
        b(true),
    );
    expect(
        "a slice whose rows never cite the file is a finding",
        fhas("`crates/alpha/src/other.rs`: no row of slice S1"),
        b(true),
    );
    expect(
        "a cited file passes",
        fhas("`crates/alpha/src/full.rs`"),
        b(false),
    );
    expect(
        "a scope exclusion the slice names passes",
        fhas("`crates/beta/src/quiet.rs`"),
        b(false),
    );
    expect(
        "a scope exclusion the slice never names is a finding",
        fhas("`crates/beta/src/loud.rs`: a `scope` exclusion"),
        b(true),
    );

    let slices = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(s, t)| (s.to_string(), t.to_string()))
            .collect()
    };
    let twice = texts(duplicate_row_ids(&slices(&[
        (
            "S1",
            "| # | R |\n|---|---|\n| 1 | a |\n| 2 | b |\n\n## More\n\n| 2 | c |\n| C3 | d |\n",
        ),
        ("S2", "| 1 | a |\n| C3 | d |\n"),
    ])));
    expect(
        "an id two rows of one slice carry is a finding, named with its lines",
        py_str_list(&twice),
        py_str_list(&[
            "slice S1: row id 2 is carried by 2 rows (lines 4, 8); keep it on the row \
                       its citations mean and give the others names",
        ]),
    );
    expect(
        "the same id in two slices is no finding",
        py_str_list(&texts(duplicate_row_ids(&slices(&[
            ("S1", "| 7 | a |\n"),
            ("S2", "| 7 | b |\n"),
        ])))),
        "[]".to_string(),
    );
    // Red if a row added with a name is not read as a row: its citations would cover no file,
    // and two rows of one name would pass.
    let named = slice_rows(&slices(&[(
        "S1",
        "| driven-reader | r | `crates/alpha/src/named.rs:3` |\n",
    )]));
    expect(
        "a named row is a row of its slice",
        b(rows_name_file(&named["S1"], "alpha", "named.rs")),
        b(true),
    );
    expect(
        "a name two rows of one slice carry is a finding",
        py_str_list(&texts(duplicate_row_ids(&slices(&[(
            "S1",
            "| one-row | a |\n| one-row | b |\n",
        )])))),
        py_str_list(&[
            "slice S1: row id one-row is carried by 2 rows (lines 1, 2); keep it on the \
                       row its citations mean and give the others names",
        ]),
    );
    out
}

/// The gate.
pub struct LogicCensusCoverage;

const CLI: Cli = Cli::new(&[
    Arg::flag(&["--check"], "check"),
    Arg::flag(&["--selftest"], "selftest"),
])
.description("R4542 (no register item) -- every crate is read by a slice of the logic census, or")
.groups(&[Group {
    dests: &["check", "selftest"],
    required: true,
}]);

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &LogicCensusCoverage;

impl Gate for LogicCensusCoverage {
    fn origin(&self) -> Origin {
        Origin::Script("scripts/lib/logic_census_coverage_gate.py")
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

    fn counts(&self, tree: &Corpus, parts: &Parts) -> Option<Result<Tallies, String>> {
        let tally = outside_the_census(tree, parts);
        Some(tally.map(|tally| Tallies::from([("outside the census".to_string(), tally)])))
    }

    fn check(&self, cx: &Context) -> Report {
        let result = cx.corpus().map_err(|e| e.to_string()).and_then(coverage);
        let (found, counts) = match result {
            Ok(done) => done,
            Err(message) => {
                return Report::refused(format!("logic-census-coverage: FAIL -- {message}"))
            }
        };
        let mut report = Report::default();
        if !found.is_empty() {
            report.code = 1;
            report.err("logic-census-coverage: FAIL -- a crate or a file is outside the logic census unseen:");
            for f in &found {
                report.err(format!("  - {f}"));
            }
            report.err(format!(
                "  A new file is placed by a row of a slice that cites it (or a new row classifying it, as {CENSUS_DIR}.md section 2 defines the classes) and a row in {FILE_TABLE}; the header of each table says what a row holds."
            ));
            return report;
        }
        report.out(format!(
            "logic-census-coverage: ok -- {} crate(s): {} read by a slice, {} excluded with a reason; {} file(s) of those crates: {} cited by a slice's rows, {} excluded with a reason",
            counts.crates,
            counts.crates - counts.crates_excluded,
            counts.crates_excluded,
            counts.files,
            counts.files - counts.files_excluded,
            counts.files_excluded
        ));
        report
    }

    fn selftest(&self, _cx: &Context) -> Report {
        let mut report = Report::default();
        let mut failures = Vec::new();
        for (name, ok, got, want) in expectations() {
            if ok {
                report.out(format!("  selftest -- {name}: ok"));
            } else {
                report.out(format!("  selftest -- {name}: FAIL got {got} want {want}"));
                failures.push(name);
            }
        }
        if failures.is_empty() {
            report.out("logic-census-coverage selftest: OK");
        } else {
            report.out(format!(
                "logic-census-coverage selftest: FAILED: {}",
                failures.join(", ")
            ));
            report.code = 1;
        }
        report
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let prog = prog(self);
        let args = match CLI.parse(prog, argv) {
            Ok(args) => args,
            Err(stop) => return stop.into(),
        };
        if args.flag("selftest") {
            self.selftest(cx)
        } else {
            self.check(cx)
        }
    }

    fn cli(&self) -> Cli {
        CLI
    }
}

#[cfg(test)]
mod tests {
    use wz_corpus::scratch::TempDir;

    use super::*;
    use crate::counts::OfFiles;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "logic_census_coverage_gate");
    }

    #[test]
    fn logic_census_coverage_gate_every_selftest_expectation_holds() {
        let failed: Vec<String> = expectations()
            .into_iter()
            .filter(|(_, ok, _, _)| !ok)
            .map(|(name, _, got, want)| format!("{name}: got {got} want {want}"))
            .collect();
        assert_eq!(failed, Vec::<String>::new());
        assert_eq!(expectations().len(), 38);
    }

    #[test]
    fn logic_census_coverage_gate_refuses_a_tree_without_its_table() {
        let corpus = Corpus::in_memory([("crates/a/Cargo.toml", "")]);
        assert_eq!(
            coverage(&corpus).err().unwrap(),
            "docs/zenoh-logic-as-sce-kinds/crates.md is missing"
        );
    }

    #[test]
    fn logic_census_coverage_gate_passes_a_tree_whose_every_crate_and_file_is_placed() {
        let corpus = Corpus::in_memory([
            ("crates/a/Cargo.toml", ""),
            ("crates/a/src/lib.rs", ""),
            ("crates/b/Cargo.toml", ""),
            (
                TABLE,
                "| `a` | S1 | |\n| `b` | excluded: test | helpers |\n",
            ),
            (FILE_TABLE, "| `crates/a/src/lib.rs` | S1 | |\n"),
            (
                "docs/zenoh-logic-as-sce-kinds/S1.md",
                "| 1 | x | `crates/a/src/lib.rs:1` |\n",
            ),
        ]);
        let (found, counts) = coverage(&corpus).unwrap();
        assert_eq!(found, Vec::<String>::new());
        assert_eq!(
            (
                counts.crates,
                counts.crates_excluded,
                counts.files,
                counts.files_excluded
            ),
            (2, 1, 1, 0)
        );
    }

    /// A tree of one crate the census reads, with the files and the rows of its slice given.
    fn tree_of(files: &[&str], file_table: &str, slice: &str) -> Corpus {
        let sources = files
            .iter()
            .map(|file| (format!("crates/a/src/{file}"), String::new()));
        Corpus::in_memory(
            [
                ("crates/a/Cargo.toml".to_string(), String::new()),
                (TABLE.to_string(), "| `a` | S1 | |\n".to_string()),
                (FILE_TABLE.to_string(), file_table.to_string()),
                (format!("{CENSUS_DIR}/S1.md"), slice.to_string()),
            ]
            .into_iter()
            .chain(sources),
        )
    }

    fn held(tree: &Corpus, parts: &Parts) -> Vec<String> {
        let tallies = GATE.counts(tree, parts).expect("the gate holds a count");
        let tally = &tallies.unwrap()["outside the census"];
        assert!(!tally.summed && tally.held.values().all(|n| *n == 1));
        tally.held.keys().cloned().collect()
    }

    const LIB_ROW: &str = "| `crates/a/src/lib.rs` | S1 | |\n";
    const LIB_CITED: &str = "| 1 | x | `crates/a/src/lib.rs:1` |\n";

    #[test]
    fn logic_census_coverage_gate_counts_a_file_that_came_with_no_row_and_a_row_whose_file_went() {
        let none: [String; 0] = [];
        let placed = tree_of(&["lib.rs"], LIB_ROW, LIB_CITED);
        assert_eq!(held(&placed, &Parts::none()), none);
        let came = held(
            &tree_of(&["lib.rs", "new.rs"], LIB_ROW, LIB_CITED),
            &Parts::none(),
        );
        assert_eq!(came.len(), 1);
        assert!(came[0].starts_with("`crates/a/src/new.rs` has no row in files.md"));
        let went = held(&tree_of(&["mod.rs"], LIB_ROW, LIB_CITED), &Parts::none());
        assert!(went
            .iter()
            .any(|key| key.starts_with("`crates/a/src/lib.rs` has a row in files.md but")));
    }

    /// Red if an edit above a row makes main's own finding another.
    #[test]
    fn logic_census_coverage_gate_counts_a_row_id_twice_by_the_id_and_not_by_its_lines() {
        let twice = format!("{LIB_CITED}| 1 | y | z |\n");
        let lower = format!("prose\n\n{twice}");
        for slice in [&twice, &lower] {
            assert_eq!(
                held(&tree_of(&["lib.rs"], LIB_ROW, slice), &Parts::none()),
                ["slice S1: row id 1"]
            );
        }
    }

    #[test]
    fn logic_census_coverage_gate_counts_no_tree_without_its_table() {
        let none = Corpus::in_memory([("crates/a/Cargo.toml", "")]);
        assert!(matches!(GATE.counts(&none, &Parts::none()), Some(Err(_))));
    }

    /// Red if what is kept outlives a file that came, a row that was written or a tree with no
    /// table, or if a source that says something else is another subject.
    #[test]
    fn logic_census_coverage_gate_reads_the_census_again_only_where_its_subject_moved() {
        let dir = TempDir::new("logic-census-kept-").expect("a directory");
        let files = OfFiles::at(dir.path.clone());
        let parts = files.parts(GATE.name());
        let lone = tree_of(&["lib.rs", "new.rs"], LIB_ROW, LIB_CITED);
        let found = held(&lone, &Parts::none());
        for _ in 0..2 {
            assert_eq!(held(&lone, &parts), found);
        }
        let excluded = format!("{LIB_ROW}| `crates/a/src/new.rs` | excluded: test | x |\n");
        let written = tree_of(&["lib.rs", "new.rs"], &excluded, LIB_CITED);
        assert_eq!(held(&written, &parts), Vec::<String>::new());
        assert_eq!(held(&lone, &parts), found);
        let of = |source: &str| {
            subject(&Corpus::in_memory([
                ("crates/a/src/lib.rs", source),
                (TABLE, "x"),
            ]))
            .unwrap()
        };
        assert_eq!(of("fn a() {}\n"), of("fn b() {}\n"));
        let none = Corpus::in_memory([("crates/a/Cargo.toml", "")]);
        assert!(matches!(GATE.counts(&none, &parts), Some(Err(_))));
    }

    #[test]
    fn logic_census_coverage_gate_takes_one_mode_as_argparse_does() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let argv = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let none = LogicCensusCoverage.main(&cx, &[]);
        assert_eq!(none.code, 2);
        assert!(none
            .stderr
            .ends_with("error: one of the arguments --check --selftest is required\n"));
        let both = LogicCensusCoverage.main(&cx, &argv(&["--sel", "--check"]));
        assert!(both
            .stderr
            .ends_with("error: argument --check: not allowed with argument --selftest\n"));
    }
}
