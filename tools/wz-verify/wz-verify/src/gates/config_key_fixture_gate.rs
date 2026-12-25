// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `config-key-fixture`: a key moved into the honoured surface changes fixtures in another crate,
//! behind `#[ignore]`, and the sites that must move with it are read here, statically.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! config_key_fixture_gate`. It is the port of the script of the same name, whose output it gave
//! byte for byte; that script is deleted, and the rule is this file's. The key sets are read by
//! [`deepenable_audit`], run-ci.sh's helper calls by [`retarget_test_refs::expand`] and its builds
//! by [`feature_closure::cargo_builds`].
//!
//! # The rule
//!
//! A key moved into the honoured configuration surface changes fixtures in another crate, behind
//! `#[ignore]`, so the sites that must move with it are read here, statically: the drop-in fixture
//! names every honoured key, the defaults leg classes every honoured key, the census fixture fills
//! no denominator-shifting subtree, a wire claim is made on a lane whose build keeps the key's
//! sink, and every honoured key has a row in the effect witness table. How many keys no upstream run
//! adjudicated is a count of [`Gate::counts`]: a landing that raises main's is refused.
//!
//! The script has no selftest: its fixtures are the named tests below.
//!
//! # Differences from the script
//!
//! 1. The files are the corpus's, where the script walks the disk (`rglob`): an ignored file
//!    under `crates/` is read there and not here.
//! 2. An input the script cannot read ends it with a traceback, exit 1: a file that is missing or
//!    not UTF-8 among the fixture test, the demo's `args.rs` and manifest, run-ci.sh, the effect
//!    witness table's witnesses and the `crates/` sources. Here each is one line on stderr naming
//!    it, exit 1, and nothing on stdout.
//! 3. A path is printed relative to the root, as the script's `rel` prints a path inside the
//!    checkout; a `SystemExit` of a key-set reader names the source under the root, as the
//!    script names it under the checkout.
//! 4. `--selftest`, which the script's argparse refuses (exit 2), is refused the same way.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::LazyLock;

use wz_corpus::argparse::{Arg, Cli};
use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

use super::rust_comments::strip_comments;
use crate::counts::Parts;
use crate::gate::{prog, Context, Gate, Origin, Reads, Report, Tallies, Tally, NO_BASE};
use crate::pylib::{deepenable_audit, feature_closure, retarget_test_refs, test_sources};
use crate::text::py_str;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &[],
};

/// What the count of the unproven keys reads (`Gate::count_reads`).
const COUNT_READS: Reads = Reads {
    graph: false,
    paths: &[EFFECT_TABLE],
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

const FIXTURE_TESTS_DIR: &str = "crates/wz-integration-tests/tests";
const FIXTURE_STEM: &str = "wz_reads_a_stock_zenohd_config";
const CRATES: &str = "crates/";
const DEMO_ARGS: &str = "crates/wz-ap-demo/src/args.rs";
const DEMO_MANIFEST: &str = "crates/wz-ap-demo/Cargo.toml";
const RUN_CI: &str = "scripts/run-ci.sh";
/// The test whose lane build decides whether a wire claim was measurable at all.
const WIRE_LEG_TEST: &str = "wz_reads_a_stock_zenohd_config";
/// The drop-in leg itself, which this gate settles statically.
const DROP_IN_LEG: &str = "a_wz_node_configured_only_by_a_stock_zenoh_config_reaches_a_real_zenohd";

/// The key sets a fixture can depend on.
const KEY_SETS: [&str; 4] = [
    "HONOURED_CONFIG_KEYS",
    "UNHONOURED_UPSTREAM_CONFIG_KEYS",
    "CONFIG_KEYS_PROVEN_ON_THE_WIRE",
    "DEEPENABLE_UPSTREAM_KEYS",
];
/// The lists whose union the drop-in fixture must name.
const HONOURED_SETS: [&str; 2] = ["HONOURED_CONFIG_KEYS", "WZ_EXTENSION_HONOURED_KEYS"];
/// The defaults leg's classes declared as `&[&str]` inside the test.
const DEFAULT_CLASS_CONSTS: [&str; 4] = [
    "STATED",
    "THE_TREE_ANSWERS_NULL",
    "A_BLOCK_ON_ONE_SIDE_AND_LEAVES_ON_THE_OTHER",
    "THE_ZENOHD_BINARY_SETS_IT",
];

const EFFECT_TABLE: &str = "docs/config-key-effect-witnesses.tsv";
const EFFECT_HEADER: [&str; 7] = [
    "key",
    "verdict",
    "witness",
    "host",
    "upstream",
    "observation",
    "note",
];
/// The one verdict that counts as proven.
const PROVEN_VERDICT: &str = "differential";
/// Verdicts that name a witness test.
const WITNESSED_VERDICTS: [&str; 3] = ["differential", "foreign", "wz-effect"];
/// Verdicts whose witness is an upstream implementation, which the row names.
const UPSTREAM_VERDICTS: [&str; 2] = ["differential", "foreign"];
/// A wz extension the pinned upstream discards: neither proven nor counted as unproven.
const EXTENSION_VERDICT: &str = "no-upstream-effect";
const VERDICTS: [&str; 6] = [
    "differential",
    "foreign",
    "wz-effect",
    "reader-only",
    "unsurveyed",
    EXTENSION_VERDICT,
];
/// What a witness observes, one per witnessed row.
const OBSERVATIONS: [&str; 4] = ["wire", "delivery", "resource", "statistical"];
/// What a witness file must contain to be the upstream side the row names.
const UPSTREAM_TOKENS: [(&str, &[&str]); 3] = [
    ("zenohd", &["zenohd"]),
    ("zenoh-c", &["zenoh_c_oracle", "libzenohc"]),
    ("zenoh-pico", &["pico"]),
];
/// How far above a fn declaration its attribute block may reach.
const ATTRIBUTE_WINDOW: usize = 40;

static TEST_ATTR: LazyLock<Re> = LazyLock::new(|| Re::new(r"#\[(?:tokio::)?test\b", pyre::NONE));
/// The literal ends at `"#` and then the `format!` call's own `)`: no trailing argument.
static FIXTURE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r##"let client_source = format!\(\s*r#\"(.*?)\"#\s*,?\s*\)"##,
        pyre::S,
    )
});
/// The test's own exception list, anchored to the iteration it belongs to.
static EXCEPTION: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        concat!(
            r"HONOURED_CONFIG_KEYS\s*\.iter\(\)\s*",
            r"(?:\.chain\(\s*WZ_EXTENSION_HONOURED_KEYS\s*\)\s*)?",
            r"\.copied\(\)\s*",
            r"((?:\.filter\([^)]*\)\s*)*)\.collect\(\)",
        ),
        pyre::NONE,
    )
});
static EXCEPTED: LazyLock<Re> = LazyLock::new(|| Re::new(r#"\*k\s*!=\s*"([^"]+)""#, pyre::NONE));
static JSON5_TOKEN: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#""[^"]*"|[A-Za-z_][A-Za-z0-9_]*|[{}\[\]:,]|[^\s{}\[\]:,"]+"#,
        pyre::NONE,
    )
});
static INTERPOLATION: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\{([A-Za-z_][A-Za-z0-9_]*)\}", pyre::NONE));
static QUOTED: LazyLock<Re> = LazyLock::new(|| Re::new(r#""([^"]+)""#, pyre::NONE));
/// The fourth class: a `Vec` of (key, expected) pairs, only the first position read.
static CLAIMS: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"let claims: Vec<\(&str, String\)> = vec!\[(.*?)\n    \];",
        pyre::S,
    )
});
static CLAIM_KEY: LazyLock<Re> = LazyLock::new(|| Re::new(r#"\(\s*"([^"]+)"\s*,"#, pyre::NONE));
/// The fifth class, credited only when the leg's own loop asserts it.
static EXTENSION_CLASS: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"for path in WZ_EXTENSION_CONFIG_KEYS \{.*?resolved\.get\(path\).*?None,",
        pyre::S,
    )
});
static FN_NAME: LazyLock<Re> = LazyLock::new(|| Re::new(r"fn\s+([A-Za-z0-9_]+)", pyre::NONE));
static GUARD: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"if\s+!cfg!\((.*?)\)\s*\{(.*?)\n    \}", pyre::S));
static PUSHED: LazyLock<Re> = LazyLock::new(|| Re::new(r#"out\.push\("([^"]+)"\)"#, pyre::NONE));
static CFG_FEATURE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#"feature\s*=\s*"([^"]+)""#, pyre::NONE));
static DROPS_FN: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"fn config_keys_the_demo_drops\(\) -> Vec<&'static str> \{(.*?)\n    out\n",
        pyre::S,
    )
});
/// The demo manifest's `[features]` table, and its rows.
static MANIFEST_FEATURES: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^\[features\]$(.*?)^\[", pyre::MS));
static MANIFEST_ROW: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^([A-Za-z0-9_-]+)\s*=\s*\[(.*?)\]", pyre::MS));

/// A test fn that reads a key set: (file, line, fn, ignored, the key sets it reads).
type Dependent = (String, usize, String, bool, Vec<&'static str>);

/// The classes of the defaults leg by name, and the anchors that did not match.
type Classes = (BTreeMap<String, Vec<String>>, Vec<String>);

/// The witnessed keys by verdict and by observation, in the table's vocabulary order.
type Grouped = Vec<(&'static str, Vec<String>)>;

/// What the effect witness site found: its failures, the keys by verdict and by observation.
type EffectSite = (Vec<String>, Grouped, Grouped);

/// A row of the effect witness table, by column; `line` is its line in the file.
#[derive(Clone, Debug, Default, PartialEq)]
struct EffectRow {
    key: String,
    verdict: String,
    witness: String,
    host: String,
    upstream: String,
    observation: String,
    note: String,
    line: usize,
}

/// The text of a tree file as `read_text` reads it, or the line that ends the run.
fn read_text(corpus: &Corpus, path: &str) -> Result<String, String> {
    match corpus.text(path) {
        Ok(Some(text)) => Ok(py::universal_newlines(text)),
        Ok(None) => Err(format!("config-key-fixture: FAIL -- {path}: no such file")),
        Err(e) => Err(format!("config-key-fixture: FAIL -- {e}")),
    }
}

/// The drop-in test, in whichever layout its crate keeps its tests.
fn fixture_test(corpus: &Corpus) -> String {
    test_sources::locate(corpus, FIXTURE_TESTS_DIR, FIXTURE_STEM)
        .unwrap_or_else(|| format!("{FIXTURE_TESTS_DIR}/{FIXTURE_STEM}.rs"))
}

/// A `const NAME: &[&str] = &[...]` declared inside a function body, comments blanked: to its
/// first `];`, which a one-line declaration needs.
fn local_const(src: &str, name: &str) -> Option<Vec<String>> {
    let anchor = Re::new(&format!(r"const {name}: &\[&str\] = &\[(.*?)\];"), pyre::S);
    let m = anchor.search(src)?;
    Some(QUOTED.findall(&strip_comments(m.g(1), false)))
}

/// Every honoured key's class in the defaults leg, and the anchors that did not match.
fn default_class_keys(corpus: &Corpus, src: &str, fixture: &str) -> Result<Classes, String> {
    let mut classes: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut problems = Vec::new();
    for name in DEFAULT_CLASS_CONSTS {
        match local_const(src, name) {
            Some(found) => {
                classes.insert(name.to_string(), found);
            }
            None => problems.push(format!(
                "could not anchor `const {name}: &[&str]` in {fixture} \u{2014} the defaults leg's \
                 classes moved or were renamed; re-anchor this gate rather than dropping the check"
            )),
        }
    }
    match CLAIMS.search(src) {
        Some(m) => {
            let body = strip_comments(m.g(1), false);
            classes.insert("claims".to_string(), CLAIM_KEY.findall(&body));
        }
        None => problems.push(
            "could not anchor the defaults leg's `let claims: Vec<(&str, String)> = vec![\u{2026}]` \
             \u{2014} the compared class is where a key with a real wz-side default lives, so this \
             gate cannot account for the surface without it"
                .to_string(),
        ),
    }
    if EXTENSION_CLASS
        .search(&strip_comments(src, false))
        .is_some()
    {
        classes.insert(
            "wz_extension".to_string(),
            deepenable_audit::rust_const(corpus, "WZ_EXTENSION_HONOURED_KEYS", None)?,
        );
    } else {
        problems.push(
            "could not anchor the defaults leg's `for path in WZ_EXTENSION_CONFIG_KEYS { \u{2026} \
             resolved.get(path) \u{2026} None }` loop \u{2014} a honoured wz extension is a key the pinned \
             upstream does not carry AT ALL, which is a different finding from resolving to null, \
             and without that loop nothing in the leg says so"
                .to_string(),
        );
    }
    Ok((classes, problems))
}

/// Every test fn under `crates/` that reads a key set, in path order.
fn dependent_tests(corpus: &Corpus) -> Result<Vec<Dependent>, String> {
    let mut rows = Vec::new();
    for file in corpus.files_in(&[format!("{CRATES}**/*.rs")]) {
        let path = file.path();
        if !path.starts_with(CRATES) || !path.ends_with(".rs") {
            continue;
        }
        let src = strip_comments(&read_text(corpus, path)?, false);
        if !KEY_SETS.iter().any(|k| src.contains(k)) {
            continue;
        }
        let lines: Vec<&str> = src.split('\n').collect();
        let starts: Vec<usize> = lines
            .iter()
            .enumerate()
            .filter(|(_, line)| TEST_ATTR.search(line).is_some())
            .map(|(i, _)| i)
            .collect();
        for (n, &i) in starts.iter().enumerate() {
            let end = starts.get(n + 1).copied().unwrap_or(lines.len());
            let body = lines[i..end].join("\n");
            let used: Vec<&'static str> = KEY_SETS
                .iter()
                .copied()
                .filter(|k| body.contains(k))
                .collect();
            if used.is_empty() {
                continue;
            }
            let name = FN_NAME
                .search(&body)
                .map_or("?".to_string(), |m| m.g(1).to_string());
            let mut j = i;
            while j > 0 && py::lstrip(lines[j - 1]).starts_with("#[") {
                j -= 1;
            }
            let mut k = i;
            while k + 1 < lines.len() && py::lstrip(lines[k + 1]).starts_with("#[") {
                k += 1;
            }
            let ignored = lines[j..=k].join("\n").contains("#[ignore");
            rows.push((path.to_string(), i + 1, name, ignored, used));
        }
    }
    Ok(rows)
}

/// The rows of the effect witness table, and every shape problem.
fn effect_rows(text: &str) -> (Vec<EffectRow>, Vec<String>) {
    let mut rows = Vec::new();
    let mut problems = Vec::new();
    let mut header_seen = false;
    for (index, line) in py::splitlines(text).into_iter().enumerate() {
        let number = index + 1;
        if py::strip(line).is_empty() || line.starts_with('#') {
            continue;
        }
        let cells: Vec<&str> = line.split('\t').collect();
        if !header_seen {
            if cells != EFFECT_HEADER {
                problems.push(format!(
                    "{EFFECT_TABLE}:{number}: the first row is not the header ({}, tab-separated)",
                    EFFECT_HEADER.join(", ")
                ));
                return (rows, problems);
            }
            header_seen = true;
            continue;
        }
        if cells.len() != EFFECT_HEADER.len() {
            problems.push(format!(
                "{EFFECT_TABLE}:{number}: {} cell(s) where the header has {}",
                cells.len(),
                EFFECT_HEADER.len()
            ));
            continue;
        }
        let cell = |i: usize| py::strip(cells[i]).to_string();
        rows.push(EffectRow {
            key: cell(0),
            verdict: cell(1),
            witness: cell(2),
            host: cell(3),
            upstream: cell(4),
            observation: cell(5),
            note: cell(6),
            line: number,
        });
    }
    if !header_seen {
        problems.push(format!("{EFFECT_TABLE} has no header row"));
    }
    (rows, problems)
}

/// Whether `func` is declared in `lines` under a test attribute: none when no fn of that
/// name is declared, false when its attribute block carries no test attribute.
fn declared_test(lines: &[&str], func: &str) -> Option<bool> {
    let decl = Re::new(
        &format!(
            r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?fn\s+{}\s*[(<]",
            pyre::escape(func)
        ),
        pyre::NONE,
    );
    let index = lines.iter().position(|line| decl.search(line).is_some())?;
    let floor = index.saturating_sub(ATTRIBUTE_WINDOW);
    let mut above = index;
    while above > floor {
        above -= 1;
        let text = py::strip(lines[above]);
        if text.is_empty() || text.starts_with('}') {
            break;
        }
        if !text.starts_with("//") && (text.ends_with(';') || text.ends_with('}')) {
            break;
        }
        if text.starts_with("#[") && TEST_ATTR.match_(text).is_some() {
            return Some(true);
        }
    }
    Some(false)
}

/// Whether a witness file names `key`, whole or by its last segment as a word.
fn names_the_key(text: &str, key: &str) -> bool {
    if text.contains(key) {
        return true;
    }
    let leaf = key.rsplit('/').next().unwrap_or(key);
    Re::new(&format!(r"\b{}\b", pyre::escape(leaf)), pyre::NONE)
        .search(text)
        .is_some()
}

fn upstream_tokens(upstream: &str) -> Option<&'static [&'static str]> {
    UPSTREAM_TOKENS
        .iter()
        .find(|(name, _)| *name == upstream)
        .map(|(_, tokens)| *tokens)
}

fn grouped(names: &[&'static str]) -> Grouped {
    names.iter().map(|name| (*name, Vec::new())).collect()
}

fn group_of<'g>(groups: &'g mut Grouped, name: &str) -> Option<&'g mut Vec<String>> {
    groups
        .iter_mut()
        .find(|(n, _)| *n == name)
        .map(|(_, keys)| keys)
}

/// A witness path as `REPO_ROOT / path_text` names it: empty and `.` parts dropped.
fn tree_path(path_text: &str) -> String {
    path_text
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect::<Vec<_>>()
        .join("/")
}

/// The honoured keys of `corpus` whose row says no upstream run adjudicated their effect
/// (extensions aside), as the count a landing does not raise.
fn unproven(corpus: &Corpus) -> Result<Tally, String> {
    if corpus.file(EFFECT_TABLE).is_none() {
        return Err(format!("{EFFECT_TABLE} is missing"));
    }
    let (rows, problems) = effect_rows(&read_text(corpus, EFFECT_TABLE)?);
    if !problems.is_empty() {
        return Err(problems.join("; "));
    }
    if rows.is_empty() {
        return Err(format!("{EFFECT_TABLE} read as EMPTY"));
    }
    Ok(Tally {
        held: rows
            .into_iter()
            .filter(|row| row.verdict != PROVEN_VERDICT && row.verdict != EXTENSION_VERDICT)
            .map(|row| (row.key, 1))
            .collect(),
        repair: format!(
            "give the key's row in {EFFECT_TABLE} a `{PROVEN_VERDICT}` witness, a run beside the \
             upstream that shows its effect"
        ),
        ..Tally::default()
    })
}

/// Grade the effect witness table against the honoured surface.
fn effect_witness_site(
    corpus: &Corpus,
    fixture: &str,
    surface: &[String],
    extensions: &[String],
    wire_keys: &[String],
) -> Result<EffectSite, String> {
    let mut failures = Vec::new();
    let mut by_verdict = grouped(&VERDICTS);
    let mut by_observation = grouped(&OBSERVATIONS);
    if corpus.file(EFFECT_TABLE).is_none() {
        return Ok((
            vec![format!("{EFFECT_TABLE} is missing")],
            by_verdict,
            by_observation,
        ));
    }
    let (rows, problems) = effect_rows(&read_text(corpus, EFFECT_TABLE)?);
    failures.extend(problems);
    if rows.is_empty() {
        failures.push(format!(
            "{EFFECT_TABLE} read as EMPTY -- a table of nothing would pass every check below"
        ));
        return Ok((failures, by_verdict, by_observation));
    }
    let population: Vec<&String> = surface.iter().chain(extensions).collect();
    let keys: Vec<&String> = rows.iter().map(|row| &row.key).collect();
    let dupes = repeated(keys.iter().copied());
    if !dupes.is_empty() {
        failures.push(format!(
            "{EFFECT_TABLE} carries {} twice; one key has one witness verdict",
            join(dupes)
        ));
    }
    let missing: Vec<&String> = population
        .iter()
        .filter(|k| !keys.contains(*k))
        .copied()
        .collect();
    if !missing.is_empty() {
        failures.push(format!(
            "{EFFECT_TABLE} has no row for {} honoured key(s): {}. A key the reader honours \
             needs a row saying what shows its effect, `unsurveyed` if nothing has looked yet",
            missing.len(),
            join(missing.iter().copied())
        ));
    }
    let stale: BTreeSet<&String> = keys
        .iter()
        .filter(|k| !population.contains(*k))
        .copied()
        .collect();
    if !stale.is_empty() {
        failures.push(format!(
            "{EFFECT_TABLE} has a row for {}, which the honoured surface no longer carries",
            join(stale)
        ));
    }

    // The resolver's negative control: a fixture builder of the drop-in file, not a test.
    let fixture_text = read_text(corpus, fixture)?;
    if declared_test(&py::splitlines(&fixture_text), "operator_config") != Some(false) {
        failures.push(format!(
            "the witness resolver did not read `operator_config` in {fixture} as a declared \
             non-test fn, so it cannot tell a test from a helper and every witness below is \
             ungraded"
        ));
    }

    let mut sources: HashMap<String, String> = HashMap::new();
    for row in &rows {
        let at = format!("{EFFECT_TABLE}:{} `{}`", row.line, row.key);
        let verdict = row.verdict.as_str();
        let Some(keys_of_verdict) = group_of(&mut by_verdict, verdict) else {
            failures.push(format!(
                "{at}: verdict `{verdict}` is not one of {}",
                VERDICTS.join(", ")
            ));
            continue;
        };
        keys_of_verdict.push(row.key.clone());
        let is_extension = extensions.contains(&row.key);
        if (verdict == EXTENSION_VERDICT) != is_extension {
            failures.push(format!(
                "{at}: `{EXTENSION_VERDICT}` is the verdict of exactly the keys of \
                 WZ_EXTENSION_HONOURED_KEYS, which the pinned upstream discards"
            ));
        }
        if UPSTREAM_VERDICTS.contains(&verdict) {
            if upstream_tokens(&row.upstream).is_none() {
                failures.push(format!(
                    "{at}: a `{verdict}` row names its upstream side, one of {}, not `{}`",
                    UPSTREAM_TOKENS.map(|(name, _)| name).join(", "),
                    row.upstream
                ));
            }
        } else if row.upstream != "-" {
            failures.push(format!(
                "{at}: a `{verdict}` row has no upstream side, so its upstream cell is `-`, not \
                 `{}`",
                row.upstream
            ));
        }
        if !WITNESSED_VERDICTS.contains(&verdict) {
            if row.witness != "-" {
                failures.push(format!(
                    "{at}: a `{verdict}` row names no witness, so its witness cell is `-`"
                ));
            }
            if row.observation != "-" {
                failures.push(format!(
                    "{at}: a `{verdict}` row has no witness to observe anything, so its \
                     observation cell is `-`, not `{}`",
                    row.observation
                ));
            }
            continue;
        }
        match group_of(&mut by_observation, &row.observation) {
            Some(observed) => observed.push(row.key.clone()),
            None => failures.push(format!(
                "{at}: a witnessed row says what its witness observes, one of {}, not `{}`",
                OBSERVATIONS.join(", "),
                row.observation
            )),
        }
        if row.host.is_empty() || row.host == "-" {
            failures.push(format!("{at}: a witnessed row names the wz host it drives"));
        }
        let (path_text, func) = match row.witness.split_once("::") {
            Some((path_text, func)) => (path_text, Some(func)),
            None => (row.witness.as_str(), None),
        };
        let Some(func) = func
            .filter(|f| !f.is_empty() && !path_text.starts_with('/') && !path_text.contains(".."))
        else {
            failures.push(format!(
                "{at}: the witness is `<path from the repository root>::<test fn>`, not `{}`",
                row.witness
            ));
            continue;
        };
        let path = tree_path(path_text);
        if corpus.file(&path).is_none() {
            failures.push(format!("{at}: the witness file {path_text} does not exist"));
            continue;
        }
        let text = read_text(corpus, &path)?;
        let text = sources.entry(path_text.to_string()).or_insert(text);
        match declared_test(&py::splitlines(text), func) {
            None => failures.push(format!("{at}: {path_text} declares no fn `{func}`")),
            Some(false) => failures.push(format!(
                "{at}: `{func}` in {path_text} is not a test, so nothing runs it as the witness"
            )),
            Some(true) => {}
        }
        if !names_the_key(text, &row.key) {
            failures.push(format!(
                "{at}: {path_text} names neither the key nor its leaf, so it is not about this key"
            ));
        }
        if UPSTREAM_VERDICTS.contains(&verdict) {
            if let Some(tokens) = upstream_tokens(&row.upstream) {
                if !tokens.iter().any(|t| text.contains(t)) {
                    failures.push(format!(
                        "{at}: {path_text} never reaches {}, so it cannot be the upstream side of \
                         a `{verdict}` row",
                        row.upstream
                    ));
                }
            }
        }
    }

    let unwitnessed_wire: Vec<&String> = wire_keys
        .iter()
        .filter(|k| {
            rows.iter()
                .find(|row| row.key == **k)
                .is_some_and(|row| !WITNESSED_VERDICTS.contains(&row.verdict.as_str()))
        })
        .collect();
    if !unwitnessed_wire.is_empty() {
        failures.push(format!(
            "{} is in CONFIG_KEYS_PROVEN_ON_THE_WIRE and its row in {EFFECT_TABLE} names no \
             witness; a wire leg reads its effect, so the row names that leg at least",
            join(unwitnessed_wire)
        ));
    }
    Ok((failures, by_verdict, by_observation))
}

/// The items that occur more than once, sorted.
fn repeated<'a>(items: impl IntoIterator<Item = &'a String>) -> BTreeSet<&'a String> {
    let mut seen: HashMap<&String, usize> = HashMap::new();
    for item in items {
        *seen.entry(item).or_default() += 1;
    }
    seen.into_iter()
        .filter(|(_, n)| *n > 1)
        .map(|(item, _)| item)
        .collect()
}

fn join<'s>(items: impl IntoIterator<Item = &'s String>) -> String {
    items
        .into_iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(", ")
}

/// A drop guard: its `cfg!` expression and the keys it drops.
type Guard = (String, Vec<String>);

/// Every guard of `config_keys_the_demo_drops` that drops a key, and the anchors that failed.
fn drop_guards(src: &str) -> (Vec<Guard>, Vec<String>) {
    let Some(m) = DROPS_FN.search(src) else {
        return (
            Vec::new(),
            vec![format!(
                "could not anchor `fn config_keys_the_demo_drops` in {DEMO_ARGS} \u{2014} the drop \
                 guards are one half of this check, so re-anchor it rather than dropping the check"
            )],
        );
    };
    let body = strip_comments(m.g(1), false);
    let guards: Vec<Guard> = GUARD
        .finditer(&body)
        .iter()
        .map(|g| (py::strip(g.g(1)).to_string(), PUSHED.findall(g.g(2))))
        .filter(|(_, keys)| !keys.is_empty())
        .collect();
    if guards.is_empty() {
        return (
            Vec::new(),
            vec![format!(
                "read ZERO drop guards out of `config_keys_the_demo_drops` in {DEMO_ARGS}. An \
                 empty guard set makes every wire claim look reachable, which is the one \
                 direction this check must never report as clean."
            )],
        );
    }
    (guards, Vec::new())
}

/// Whether a `cfg!` expression holds for `features`: a bare `feature = "x"`, an `all(..)`
/// or an `any(..)` of them; any other shape is the script's `ValueError` text.
fn cfg_satisfied(expr: &str, features: &BTreeSet<String>) -> Result<bool, String> {
    let names = CFG_FEATURE.findall(expr);
    if names.is_empty() {
        return Err(format!(
            "no feature named in cfg expression {}",
            py_str(expr)
        ));
    }
    if expr.starts_with("all(") {
        return Ok(names.iter().all(|n| features.contains(n)));
    }
    if expr.starts_with("any(") {
        return Ok(names.iter().any(|n| features.contains(n)));
    }
    if names.len() == 1 && expr.starts_with("feature") {
        return Ok(features.contains(&names[0]));
    }
    Err(format!("unrecognised cfg expression {}", py_str(expr)))
}

/// `named` and every demo feature they enable, read from the demo's own manifest.
fn demo_feature_closure(manifest: &str, named: &BTreeSet<String>) -> BTreeSet<String> {
    let mut table: HashMap<String, Vec<String>> = HashMap::new();
    if let Some(block) = MANIFEST_FEATURES.search(manifest) {
        for row in MANIFEST_ROW.finditer(block.g(1)) {
            let own = QUOTED
                .findall(row.g(2))
                .into_iter()
                .filter(|v| !v.contains('/'))
                .collect();
            table.insert(row.g(1).to_string(), own);
        }
    }
    let mut out = named.clone();
    let mut queue: Vec<String> = named.iter().cloned().collect();
    while let Some(next) = queue.pop() {
        for enabled in table.get(&next).into_iter().flatten() {
            if out.insert(enabled.clone()) {
                queue.push(enabled.clone());
            }
        }
    }
    out
}

/// The features of the demo build nearest before the wire leg's own invocation.
fn wire_leg_lane_features(run_ci: &str) -> (BTreeSet<String>, Vec<String>) {
    let txt = retarget_test_refs::expand(run_ci, false);
    let Some(invocation) = txt.find(&format!("--test {WIRE_LEG_TEST} ")) else {
        return (
            BTreeSet::new(),
            vec![format!(
                "could not find the wire leg's `--test {WIRE_LEG_TEST}` invocation in {RUN_CI} \
                 \u{2014} without it this gate cannot say which build the wire claims were measured on"
            )],
        );
    };
    let last = feature_closure::cargo_builds(&txt)
        .into_iter()
        .filter(|(offset, package, _)| {
            *offset < invocation && package.as_deref() == Some("wz-ap-demo")
        })
        .map(|(_, _, feats)| feats)
        .next_back();
    match last {
        Some(feats) if !feats.is_empty() => (feats.into_iter().collect(), Vec::new()),
        _ => (
            BTreeSet::new(),
            vec![format!(
                "found the wire leg's invocation in {RUN_CI} but no `cargo build -p wz-ap-demo \
                 --features \u{2026}` before it \u{2014} the lane's binary is what the wire claims are about"
            )],
        ),
    }
}

/// The JSON5 literal a `fn <name>(port: u16) -> String` returns.
fn fixture_fn_literal(src: &str, name: &str) -> Option<String> {
    let anchor = Re::new(
        &format!(r##"fn {name}\(port: u16\) -> String \{{\s*format!\(\s*r#\"(.*?)\"#\s*,?\s*\)"##),
        pyre::S,
    );
    anchor.search(src).map(|m| m.g(1).to_string())
}

/// Every key path the JSON5 fixture names, interior nodes included.
fn fixture_key_paths(literal: &str) -> Vec<String> {
    let body = INTERPOLATION.sub_str(literal, "\"<interp>\"");
    let body = body.replace("{{", "{").replace("}}", "}");
    let body = strip_comments(&body, false);
    let toks = JSON5_TOKEN.findall(&body);
    let mut paths = Vec::new();
    let mut stack: Vec<Option<String>> = Vec::new();
    let mut pending: Option<String> = None;
    for (i, tok) in toks.iter().enumerate() {
        match tok.as_str() {
            "{" => stack.push(pending.take()),
            "}" => {
                stack.pop();
                pending = None;
            }
            "," => pending = None,
            ":" => {}
            _ if toks.get(i + 1).is_some_and(|t| t == ":") => {
                let name = py::strip_chars(tok, "\"").to_string();
                let mut parts: Vec<&str> = stack
                    .iter()
                    .filter_map(|p| p.as_deref())
                    .filter(|p| !p.is_empty())
                    .collect();
                parts.push(&name);
                paths.push(parts.join("/"));
                if toks.get(i + 2).is_some_and(|t| t == "{") {
                    pending = Some(name);
                }
            }
            _ => {}
        }
    }
    paths
}

/// The paths a fixture fills below a denominator-shifting key: (path, key).
fn filled_below(literal: &str, deepenable: &[String]) -> Vec<(String, String)> {
    fixture_key_paths(literal)
        .into_iter()
        .filter_map(|path| {
            deepenable
                .iter()
                .find(|key| path.starts_with(&format!("{key}/")))
                .map(|key| (path, key.clone()))
        })
        .collect()
}

/// An early refusal: the script prints it on stderr and returns 1.
fn refusal(message: String) -> Report {
    let mut out = Report::default();
    out.err(message);
    out.code = 1;
    out
}

fn run(corpus: &Corpus, verbose: bool) -> Result<Report, String> {
    let fixture = fixture_test(corpus);
    let rows = dependent_tests(corpus)?;
    let ignored: Vec<&Dependent> = rows.iter().filter(|r| r.3).collect();
    let reachable: Vec<&Dependent> = rows.iter().filter(|r| !r.3).collect();
    if rows.is_empty() {
        return Ok(refusal(format!(
            "config-key-fixture FAIL: no test reads any of {}. Either those constants were \
             renamed or this gate's walk broke \u{2014} both make a green run meaningless.",
            KEY_SETS.join(", ")
        )));
    }
    if ignored.is_empty() {
        return Ok(refusal(
            "config-key-fixture FAIL: no key-set-dependent test is `#[ignore]`d, so this gate is \
             guarding nothing. That is either a real improvement (the fixtures reached a default \
             lane) or a broken walk \u{2014} say which, in the round that caused it."
                .to_string(),
        ));
    }

    let mut honoured: Vec<String> = Vec::new();
    for name in HONOURED_SETS {
        let part = deepenable_audit::rust_const(corpus, name, None)?;
        if part.is_empty() {
            return Ok(refusal(format!(
                "config-key-fixture FAIL: {name} read as empty."
            )));
        }
        honoured.extend(part);
    }

    let test_src = read_text(corpus, &fixture)?;
    let Some(m) = FIXTURE.search(&test_src) else {
        return Ok(refusal(format!(
            "config-key-fixture FAIL: could not anchor the drop-in fixture on `let client_source = \
             format!(r#\"\u{2026}\"#)` in {fixture}. The fixture moved or was renamed; re-anchor this \
             gate rather than deleting it."
        )));
    };
    let Some(e) = EXCEPTION.search(&test_src) else {
        return Ok(refusal(
            "config-key-fixture FAIL: could not anchor the fixture's own exception list \
             (`HONOURED_CONFIG_KEYS.iter().copied().filter(\u{2026}).collect()`). This gate refuses \
             to carry its own copy of that list, so it cannot proceed without reading the test's."
                .to_string(),
        ));
    };
    let excepted = EXCEPTED.findall(e.g(1));
    let named: BTreeSet<String> = fixture_key_paths(m.g(1)).into_iter().collect();
    let in_scope: Vec<&String> = honoured.iter().filter(|k| !excepted.contains(*k)).collect();
    let missing: Vec<&String> = in_scope
        .iter()
        .filter(|k| !named.contains(**k))
        .copied()
        .collect();
    if in_scope.is_empty() {
        return Ok(refusal(
            "config-key-fixture FAIL: every honoured key is excepted, so nothing was checked."
                .to_string(),
        ));
    }

    let mut failures: Vec<String> = Vec::new();
    if !missing.is_empty() {
        failures.push(format!(
            "the drop-in fixture in {fixture} does not name {} honoured key(s): {}. That leg \
             asserts the fixture names every honoured key a connecting client can carry, so it \
             will RED \u{2014} and only on hosted Layer Z, which needs zenohd and a `--features \
             zenoh-config` demo. Add the key to the JSON5 in the round that honours it, or except \
             it there with a reason.",
            missing.len(),
            join(missing.iter().copied())
        ));
    }
    let stale_exceptions: Vec<&String> =
        excepted.iter().filter(|k| !honoured.contains(*k)).collect();
    if !stale_exceptions.is_empty() {
        failures.push(format!(
            "the fixture excepts {}, which HONOURED_CONFIG_KEYS no longer contains \u{2014} an \
             exception that has outlived its fact still narrows the check.",
            join(stale_exceptions)
        ));
    }

    // The second site: the defaults leg's accounting.
    let (classes, class_problems) = default_class_keys(corpus, &test_src, &fixture)?;
    let no_class_problem = class_problems.is_empty();
    failures.extend(class_problems);
    let accounted: Vec<&String> = classes.values().flatten().collect();
    let accounted_set: BTreeSet<&String> = accounted.iter().copied().collect();
    if no_class_problem {
        if accounted.is_empty() {
            failures.push(
                "the defaults leg's four classes read as EMPTY \u{2014} an accounting of nothing \
                 passes every comparison below, which is the one direction this gate must never \
                 report as clean."
                    .to_string(),
            );
        }
        let dupes = repeated(accounted.iter().copied());
        if !dupes.is_empty() {
            failures.push(format!(
                "the defaults leg classes {} twice \u{2014} a key in two classes is two different \
                 decisions about one silence.",
                join(dupes)
            ));
        }
        let unclassed: Vec<&String> = honoured
            .iter()
            .filter(|k| !accounted_set.contains(k))
            .collect();
        if !unclassed.is_empty() {
            failures.push(format!(
                "the defaults leg does not class {}. Every honoured key needs a decision about \
                 what wz falls back to when the file is silent \u{2014} compared, or named as one \
                 the tree cannot answer. This is what redded hosted Layer Z after R2141, and only \
                 a built zenohd would otherwise say so.",
                join(unclassed)
            ));
        }
        let orphaned: Vec<&String> = accounted_set
            .iter()
            .filter(|k| !honoured.contains(**k))
            .copied()
            .collect();
        if !orphaned.is_empty() {
            failures.push(format!(
                "the defaults leg classes {}, which HONOURED_CONFIG_KEYS no longer contains \
                 \u{2014} a class that has outlived its key.",
                join(orphaned)
            ));
        }
    }

    // The third site: the census fixture fills no denominator-shifting subtree.
    let deepenable = deepenable_audit::rust_const(corpus, "DEEPENABLE_UPSTREAM_KEYS", None)?;
    if deepenable.is_empty() {
        return Ok(refusal(
            "config-key-fixture FAIL: DEEPENABLE_UPSTREAM_KEYS read as empty, so no path can sit \
             below one and the census check below would pass on any fixture at all."
                .to_string(),
        ));
    }
    let census_literal = fixture_fn_literal(&test_src, "census_config");
    let control_literal = fixture_fn_literal(&test_src, "operator_config");
    let mut census_filled: Vec<(String, String)> = Vec::new();
    let mut control_filled: Vec<(String, String)> = Vec::new();
    match (&census_literal, &control_literal) {
        (Some(census), Some(control)) => {
            census_filled = filled_below(census, &deepenable);
            control_filled = filled_below(control, &deepenable);
            if !census_filled.is_empty() {
                let shown: Vec<String> = census_filled
                    .iter()
                    .map(|(p, k)| format!("`{p}` (below `{k}`)"))
                    .collect();
                failures.push(format!(
                    "the census fixture fills {} in {fixture}. Those are subtrees a real zenohd \
                     resolves as ONE leaf when unset, so the census would report the fixture's \
                     surface as the upstream denominator. Keep `census_config` filling nothing \
                     optional; put the shape in `operator_config`, which is not what the \
                     denominator is taken from.",
                    shown.join(", ")
                ));
            }
            if control_filled.is_empty() {
                failures.push(format!(
                    "the positive control found NO filled subtree in `operator_config` \
                     ({fixture}). That fixture is supposed to look like a real operator's file, \
                     and the census check above is only meaningful if this walk can see the \
                     shape it forbids \u{2014} an empty control means the walk broke, not that the \
                     tree is clean."
                ));
            }
        }
        _ => {
            let missing_fn = if census_literal.is_none() {
                "census_config"
            } else {
                "operator_config"
            };
            failures.push(format!(
                "could not anchor `fn {missing_fn}(port: u16) -> String` in {fixture}. The \
                 census denominator comes from that fixture, so this gate cannot say whether it \
                 fills a subtree \u{2014} re-anchor it rather than dropping the check."
            ));
        }
    }

    // The fourth site: the lane that measured a wire claim keeps the key's sink.
    let (guards, guard_problems) = drop_guards(&read_text(corpus, DEMO_ARGS)?);
    failures.extend(guard_problems);
    let (lane_named, lane_problems) = wire_leg_lane_features(&read_text(corpus, RUN_CI)?);
    failures.extend(lane_problems);
    let wire_keys = deepenable_audit::rust_const(corpus, "CONFIG_KEYS_PROVEN_ON_THE_WIRE", None)?;
    let mut lane_closure: BTreeSet<String> = BTreeSet::new();
    let mut unreachable: Vec<(String, String)> = Vec::new();
    let mut control_dropped: Vec<String> = Vec::new();
    let mut in_lane_scope: Vec<(String, String)> = Vec::new();
    if !guards.is_empty() && !lane_named.is_empty() {
        lane_closure = demo_feature_closure(&read_text(corpus, DEMO_MANIFEST)?, &lane_named);
        let nothing = BTreeSet::new();
        let mut graded = || -> Result<(), String> {
            for (expr, keys) in &guards {
                let held = cfg_satisfied(expr, &lane_closure)?;
                if !cfg_satisfied(expr, &nothing)? {
                    control_dropped.extend(keys.iter().cloned());
                }
                for key in keys {
                    if !wire_keys.contains(key) {
                        continue;
                    }
                    in_lane_scope.push((key.clone(), expr.clone()));
                    if !held {
                        unreachable.push((key.clone(), expr.clone()));
                    }
                }
            }
            Ok(())
        };
        if let Err(e) = graded() {
            failures.push(format!(
                "a drop guard in {DEMO_ARGS} is in a shape this gate cannot read ({e}); teach the \
                 reader the shape rather than letting an unread guard count as satisfied"
            ));
        }
        for (key, expr) in &unreachable {
            failures.push(format!(
                "`{key}` is in CONFIG_KEYS_PROVEN_ON_THE_WIRE and the lane that runs the wire leg \
                 builds wz-ap-demo WITHOUT what `!cfg!({expr})` needs, so the demo drops the key \
                 there. A wire claim is a claim that a leg read the value off a frame the node \
                 WROTE; a node that cannot expand the key writes no such frame. Add the feature \
                 to that lane's build line, or take the key out of the wire list."
            ));
        }
        if control_dropped.is_empty() {
            failures.push(format!(
                "the positive control dropped NO key when handed an empty feature set, so \
                 `cfg_satisfied` is not reading the guards in {DEMO_ARGS}. A reader that answers \
                 'satisfied' to everything reports every lane clean."
            ));
        }
    }

    // The fifth site: the effect witness of every honoured key.
    let surface = deepenable_audit::honoured_surface(corpus, None)?;
    let extensions = deepenable_audit::rust_const(corpus, "WZ_EXTENSION_HONOURED_KEYS", None)?;
    let (effect_failures, by_verdict, by_observation) =
        effect_witness_site(corpus, &fixture, &surface, &extensions, &wire_keys)?;
    failures.extend(effect_failures);

    let mut out = Report::default();
    if verbose {
        for (verdict, keys) in &by_verdict {
            if *verdict == PROVEN_VERDICT || *verdict == EXTENSION_VERDICT {
                continue;
            }
            for key in keys {
                out.out(format!("  unproven {key} \u{2014} {verdict}"));
            }
        }
        for (f, ln, name, _, used) in &ignored {
            out.out(format!("  guard {f}:{ln} {name} <- {}", used.join(",")));
        }
        for (f, ln, name, _, used) in &reachable {
            out.out(format!("  local {f}:{ln} {name} <- {}", used.join(",")));
        }
        for k in &excepted {
            out.out(format!(
                "  skip  {k} \u{2014} excepted by the fixture's own filter"
            ));
        }
    }
    out.out(format!(
        "config-key-fixture: {} honoured key(s); {} checked against the drop-in fixture, {} \
         excepted by the test's own filter",
        honoured.len(),
        in_scope.len(),
        excepted.len()
    ));
    out.out(format!(
        "  population: {} key-set-dependent test(s) \u{2014} {} behind `#[ignore]` (no default \
         lane reaches them), {} a default lane does",
        rows.len(),
        ignored.len(),
        reachable.len()
    ));
    let others = ignored.iter().filter(|r| r.2 != DROP_IN_LEG).count();
    out.out(format!(
        "  of those {}, this gate settles the drop-in fixture statically; the other {others} \
         judge wz against a RUNNING zenohd, which no static read can stand in for",
        ignored.len()
    ));
    if !classes.is_empty() {
        let breakdown: Vec<String> = classes
            .iter()
            .map(|(name, members)| format!("{name}={}", members.len()))
            .collect();
        out.out(format!(
            "  defaults leg: {} honoured key(s) classed ({})",
            accounted_set.len(),
            breakdown.join(", ")
        ));
    }
    if census_literal.is_some() && control_literal.is_some() {
        let fills: Vec<&str> = control_filled.iter().map(|(p, _)| p.as_str()).collect();
        out.out(format!(
            "  census fixture: {} denominator-shifting key(s), {} filled by `census_config`; \
             control `operator_config` fills {}",
            deepenable.len(),
            census_filled.len(),
            fills.join(", ")
        ));
    }
    if !guards.is_empty() && !lane_named.is_empty() {
        let scope: Vec<&str> = in_lane_scope.iter().map(|(k, _)| k.as_str()).collect();
        let scope = if scope.is_empty() {
            "none".to_string()
        } else {
            scope.join(", ")
        };
        out.out(format!(
            "  wire lane: {} wire-proven key(s), {} with a feature-dependent sink ({scope}); the \
             leg's lane names {} feature(s), {} after the manifest's own closure; control drops \
             {} key(s) at no features",
            wire_keys.len(),
            in_lane_scope.len(),
            lane_named.len(),
            lane_closure.len(),
            control_dropped.len()
        ));
    }
    let unproven = unproven(corpus).map_or_else(|why| why, |tally| tally.total().to_string());
    let verdicts: Vec<String> = by_verdict
        .iter()
        .map(|(verdict, keys)| format!("{verdict}={}", keys.len()))
        .collect();
    out.out(format!(
        "  effect witnesses: {} honoured key(s) in {EFFECT_TABLE} -- {}; unproven \
         {unproven} ({NO_BASE})",
        surface.len() + extensions.len(),
        verdicts.join(", ")
    ));
    let observed: Vec<String> = by_observation
        .iter()
        .map(|(observation, keys)| format!("{observation}={}", keys.len()))
        .collect();
    out.out(format!("  observed by: {}", observed.join(", ")));
    if !failures.is_empty() {
        out.err("config-key-fixture FAIL:");
        for line in &failures {
            out.err(format!("  - {line}"));
        }
        out.code = 1;
    }
    Ok(out)
}

/// The gate.
pub struct ConfigKeyFixtureGate;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &ConfigKeyFixtureGate;

const CLI: Cli = Cli::new(&[Arg::flag(&["--verbose"], "verbose")]);

impl ConfigKeyFixtureGate {
    fn tree(&self, cx: &Context, verbose: bool) -> Report {
        let corpus = match cx.corpus() {
            Ok(corpus) => corpus,
            Err(e) => return Report::refused(format!("config-key-fixture: FAIL -- {e}")),
        };
        run(corpus, verbose).unwrap_or_else(Report::refused)
    }
}

impl Gate for ConfigKeyFixtureGate {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify config_key_fixture_gate")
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

    /// Its command line takes no `--selftest`, as its script's did not, and no lane runs one.
    #[cfg(test)]
    fn takes_selftest(&self) -> bool {
        false
    }

    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    fn cli(&self) -> Cli {
        CLI
    }

    fn check(&self, cx: &Context) -> Report {
        self.tree(cx, false)
    }

    fn count_reads(&self) -> Option<Reads> {
        Some(COUNT_READS)
    }

    fn counts(&self, tree: &Corpus, _parts: &Parts) -> Option<Result<Tallies, String>> {
        Some(
            unproven(tree)
                .map(|tally| Tallies::from([("unproven honoured keys".to_string(), tally)])),
        )
    }

    /// The script has no selftest: its argparse refuses `--selftest` as it refuses any word it
    /// does not declare.
    fn selftest(&self, cx: &Context) -> Report {
        self.main(cx, &["--selftest".to_string()])
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let args = match CLI.parse(prog(self), argv) {
            Ok(args) => args,
            Err(stop) => return stop.into(),
        };
        self.tree(cx, args.flag("verbose"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "config_key_fixture_gate");
    }

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    fn set(items: &[&str]) -> BTreeSet<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn config_key_fixture_gate_reads_every_key_path_of_a_json5_literal() {
        let literal = concat!(
            "{{\n",
            "  mode: \"client\",\n",
            "  // a \"note\": 1\n",
            "  connect: {{ endpoints: [\"tcp/x\"], retry: {{ period_init_ms: 1 }} }},\n",
            "  listen: {{ port: {port} }},\n",
            "  metadata: {{ name: \"x\" }},\n",
            "}}",
        );
        assert_eq!(
            fixture_key_paths(literal),
            strings(&[
                "mode",
                "connect",
                "connect/endpoints",
                "connect/retry",
                "connect/retry/period_init_ms",
                "listen",
                "listen/port",
                "metadata",
                "metadata/name",
            ])
        );
        assert_eq!(
            filled_below(literal, &strings(&["metadata", "connect/retry"])),
            vec![
                (
                    "connect/retry/period_init_ms".to_string(),
                    "connect/retry".to_string()
                ),
                ("metadata/name".to_string(), "metadata".to_string()),
            ]
        );
    }

    const DEFAULTS_LEG: &str = concat!(
        "fn t() {\n",
        "    const STATED: &[&str] = &[\"a\", \"b\"]; // \"c\"\n",
        "    const THE_TREE_ANSWERS_NULL: &[&str] = &[\n",
        "        // \"nope\"\n",
        "        \"d\",\n",
        "    ];\n",
        "    const A_BLOCK_ON_ONE_SIDE_AND_LEAVES_ON_THE_OTHER: &[&str] = &[];\n",
        "    const THE_ZENOHD_BINARY_SETS_IT: &[&str] = &[\"e\"];\n",
        "    let claims: Vec<(&str, String)> = vec![\n",
        "        (\"f\", x()),\n",
        "        // (\"g\", y()),\n",
        "    ];\n",
        "    for path in WZ_EXTENSION_CONFIG_KEYS {\n",
        "        assert_eq!(resolved.get(path), None, \"{path}\");\n",
        "    }\n",
        "}\n",
    );

    fn source_corpus() -> Corpus {
        Corpus::in_memory([(
            deepenable_audit::SOURCE,
            "pub const WZ_EXTENSION_HONOURED_KEYS: &[&str] = &[\"routing/x\"];\n",
        )])
    }

    #[test]
    fn config_key_fixture_gate_classes_the_defaults_leg_from_its_own_lists() {
        let corpus = source_corpus();
        let (classes, problems) =
            default_class_keys(&corpus, DEFAULTS_LEG, "f.rs").expect("the source reads");
        assert_eq!(problems, Vec::<String>::new());
        let read: Vec<(&str, Vec<String>)> = classes
            .iter()
            .map(|(name, keys)| (name.as_str(), keys.clone()))
            .collect();
        assert_eq!(
            read,
            vec![
                ("A_BLOCK_ON_ONE_SIDE_AND_LEAVES_ON_THE_OTHER", vec![]),
                ("STATED", strings(&["a", "b"])),
                ("THE_TREE_ANSWERS_NULL", strings(&["d"])),
                ("THE_ZENOHD_BINARY_SETS_IT", strings(&["e"])),
                ("claims", strings(&["f"])),
                ("wz_extension", strings(&["routing/x"])),
            ]
        );
        let without = DEFAULTS_LEG
            .replace("let claims", "let other")
            .replace("for path in", "for p in");
        let (_, problems) = default_class_keys(&corpus, &without, "f.rs").expect("reads");
        assert_eq!(problems.len(), 2);
        assert!(problems[0].starts_with("could not anchor the defaults leg's `let claims"));
        assert!(problems[1].contains("WZ_EXTENSION_CONFIG_KEYS"));
    }

    #[test]
    fn config_key_fixture_gate_reads_a_cfg_guard_for_what_it_means() {
        let features = set(&["a"]);
        assert_eq!(cfg_satisfied("feature = \"a\"", &features), Ok(true));
        assert_eq!(
            cfg_satisfied("all(feature = \"a\", feature = \"b\")", &features),
            Ok(false)
        );
        assert_eq!(
            cfg_satisfied("any(feature = \"a\", feature = \"b\")", &features),
            Ok(true)
        );
        assert_eq!(
            cfg_satisfied("not(feature = \"a\")", &features),
            Err("unrecognised cfg expression 'not(feature = \"a\")'".to_string())
        );
        assert_eq!(
            cfg_satisfied("test", &features),
            Err("no feature named in cfg expression 'test'".to_string())
        );
    }

    #[test]
    fn config_key_fixture_gate_reads_the_drop_guards_that_drop_a_key() {
        let src = concat!(
            "fn config_keys_the_demo_drops() -> Vec<&'static str> {\n",
            "    let mut out = Vec::new();\n",
            "    if !cfg!(feature = \"transport-qos\") {\n",
            "        out.push(\"transport/multicast/qos/enabled\");\n",
            "    }\n",
            "    if !cfg!(any(feature = \"a\", feature = \"b\")) {\n",
            "        // out.push(\"commented/out\");\n",
            "    }\n",
            "    out\n",
            "}\n",
        );
        assert_eq!(
            drop_guards(src),
            (
                vec![(
                    "feature = \"transport-qos\"".to_string(),
                    strings(&["transport/multicast/qos/enabled"])
                )],
                vec![]
            )
        );
        let (none, problems) = drop_guards("fn other() {}\n");
        assert!(none.is_empty());
        assert!(problems[0].starts_with("could not anchor `fn config_keys_the_demo_drops`"));
    }

    #[test]
    fn config_key_fixture_gate_tells_a_test_from_a_helper() {
        let lines = [
            "fn helper() {}",
            "/// #[test] in prose",
            "fn operator_config(port: u16) -> String {",
            "}",
            "#[tokio::test]",
            "#[ignore = \"x\"]",
            "async fn a_test() {}",
        ];
        assert_eq!(declared_test(&lines, "operator_config"), Some(false));
        assert_eq!(declared_test(&lines, "a_test"), Some(true));
        assert_eq!(declared_test(&lines, "absent"), None);
        assert!(names_the_key(
            "period_init_ms: 1",
            "connect/retry/period_init_ms"
        ));
        assert!(names_the_key("x a/b", "a/b"));
        assert!(!names_the_key("ab", "a/b"));
    }

    #[test]
    fn config_key_fixture_gate_reads_the_effect_table_by_its_header() {
        let text = "# commentary\n\nkey\tverdict\twitness\thost\tupstream\tobservation\tnote\nk1\tunsurveyed\t-\t-\t-\t-\t n \nk2\tbad\n";
        let (rows, problems) = effect_rows(text);
        assert_eq!(
            rows,
            vec![EffectRow {
                key: "k1".into(),
                verdict: "unsurveyed".into(),
                witness: "-".into(),
                host: "-".into(),
                upstream: "-".into(),
                observation: "-".into(),
                note: "n".into(),
                line: 4,
            }]
        );
        assert_eq!(
            problems,
            strings(&[concat!(
                "docs/config-key-effect-witnesses.tsv",
                ":5: 2 cell(s) where the header has 7"
            )])
        );
        let (_, problems) = effect_rows("key\tverdict\n");
        assert!(problems[0].contains("the first row is not the header (key, verdict, witness"));
        let (_, problems) = effect_rows("# only\n");
        assert_eq!(
            problems,
            strings(&["docs/config-key-effect-witnesses.tsv has no header row"])
        );
    }

    #[test]
    fn config_key_fixture_gate_counts_each_key_no_upstream_run_adjudicated() {
        let header = EFFECT_HEADER.join("\t");
        let row = |key: &str, verdict: &str| format!("{key}\t{verdict}\t-\t-\t-\t-\t-\n");
        let counted = |rows: &str| {
            let corpus = Corpus::in_memory([(EFFECT_TABLE, format!("{header}\n{rows}"))]);
            GATE.counts(&corpus, &Parts::none())
                .expect("the gate holds a count")
                .map(|tallies| {
                    let held = &tallies["unproven honoured keys"].held;
                    held.keys().cloned().collect::<Vec<_>>()
                })
        };
        let rows = row("a", PROVEN_VERDICT) + &row("b", EXTENSION_VERDICT) + &row("c", "foreign");
        // Red when a key that is proven, or one the upstream discards, is counted.
        assert_eq!(counted(&rows), Ok(strings(&["c"])));
        // Red when a row that does not read, or a table of none, is counted as nothing.
        assert!(counted(&(rows + "d\tunsurveyed\n")).is_err());
        assert!(counted("").is_err());
        let none = Corpus::in_memory([("docs/a.md", "prose\n")]);
        assert!(matches!(GATE.counts(&none, &Parts::none()), Some(Err(_))));
    }

    #[test]
    fn config_key_fixture_gate_closes_the_lane_features_over_the_manifest() {
        let manifest = concat!(
            "[package]\n",
            "name = \"wz-ap-demo\"\n",
            "[features]\n",
            "default = []\n",
            "router-multicast-faces = [\"router-hat-router\", \"wz/x\"]\n",
            "router-hat-router = [\"base\"]\n",
            "base = []\n",
            "[dependencies]\n",
        );
        assert_eq!(
            demo_feature_closure(manifest, &set(&["router-multicast-faces"])),
            set(&["base", "router-hat-router", "router-multicast-faces"])
        );
        let run_ci = concat!(
            "layer_z() {\n",
            "    (cd crates && cargo build -p wz-ap-demo --features zenoh-config,transport-qos)\n",
            "    wz_test_args wz-integration-tests wz_reads_a_stock_zenohd_config\n",
            "    (cd crates && cargo test -p wz-integration-tests \"${WZ_TEST_ARGS[@]}\" -- --ignored)\n",
            "}\n",
        );
        assert_eq!(
            wire_leg_lane_features(run_ci),
            (set(&["transport-qos", "zenoh-config"]), vec![])
        );
        let (none, problems) = wire_leg_lane_features("layer_z() {\n}\n");
        assert!(none.is_empty());
        assert!(problems[0].starts_with("could not find the wire leg's"));
    }

    #[test]
    fn config_key_fixture_gate_refuses_a_population_it_cannot_grade() {
        let empty = run(&Corpus::in_memory([("README.md", "")]), false).expect("runs");
        assert_eq!(empty.code, 1);
        assert_eq!(empty.stdout, "");
        assert!(empty
            .stderr
            .starts_with("config-key-fixture FAIL: no test reads any of HONOURED_CONFIG_KEYS, "));
        let reached = run(
            &Corpus::in_memory([(
                "crates/a/src/lib.rs",
                "#[test]\nfn t() { let _ = HONOURED_CONFIG_KEYS; }\n",
            )]),
            false,
        )
        .expect("runs");
        assert_eq!(reached.code, 1);
        assert!(reached
            .stderr
            .starts_with("config-key-fixture FAIL: no key-set-dependent test is `#[ignore]`d"));
    }

    #[test]
    fn config_key_fixture_gate_takes_only_its_verbose_flag() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let refused = ConfigKeyFixtureGate.selftest(&cx);
        assert_eq!(refused.code, 2);
        assert!(refused
            .stderr
            .ends_with("error: unrecognized arguments: --selftest\n"));
    }
}
