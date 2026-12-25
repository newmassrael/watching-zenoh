// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zephyr-board-table`: the Zephyr board table (`deploy/zephyr-boards.json`) and what each row's
//! grade may claim, read off the tree rather than off the row.
//!
//! The pre-push hook and `scripts/run-ci.sh` run this gate as `scripts/wz-verify.sh
//! zephyr_board_table_gate`, in place of its script. The script stays for the modules that import
//! it (`admin_node_verdict`), until they are ported.
//!
//! The port of `scripts/lib/zephyr_board_table_gate.py`, whose docstring states the ten checks.
//! Its modes are the script's: none (the check), `--selftest`, and `--build-rows`, the rows
//! Layer Qzb builds; each prints what the script prints, on the same stream, with its exit code.
//!
//! Deliberate differences:
//!
//! 1. A table value is compared as JSON: Python takes `true` for `1` (a `schema` of `true` passes
//!    there), and where a path or a name is made of a value that is no string, Python raises
//!    `TypeError` and this reads the value's `str()`.
//! 2. A `conf_overlay` or `dtc_overlay` that is not a list holds no overlay here; Python iterates a
//!    string's characters or a dict's keys.
//! 3. When the table cannot be read, the text after `cannot read deploy/zephyr-boards.json: ` is
//!    serde_json's for a document that is not JSON (an absent table is named as Python's
//!    `OSError` names it).
//! 4. A ledger that cannot be read as one is refused with one stderr line, exit 1, where the
//!    script raises `LedgerRefused`, a traceback with exit 1.
//! 5. The files are the corpus's (the tracked files) and a path is read after
//!    `posixpath.normpath`; a file read as text that is not UTF-8 is decoded with replacement
//!    where Python raises.
//! 6. A step number of `verdict_steps` past a 64-bit integer, or written in digits other than
//!    ASCII, is read as a scope not of the form.
//! 7. A lane's text is read as bash splits `run-ci.sh` (`wz_corpus::shell`), where the script
//!    ends a function at the first `}` in column 0 and reads its comments as code; a `run-ci.sh`
//!    that cannot be split is a finding of each row a lane boots.

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::LazyLock;

use wz_corpus::py::{self, decode_replace, dirname, normpath, universal_newlines, Dump, J};
use wz_corpus::pyre::{self, Re};
use wz_corpus::shell::{function_closure, parse_shell, ShellDefs};
use wz_corpus::Corpus;

use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::gates::atomic_ledger::{changelog_entries, entry, Entries};
use crate::text::{py_str, py_str_list, py_tuple};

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
    paths: &[],
    env: &[],
    outside: &[],
};

const TABLE: &str = "deploy/zephyr-boards.json";
const RUN_CI: &str = "scripts/run-ci.sh";
const CI_YML: &str = ".github/workflows/ci.yml";

const GRADES: [&str; 4] = ["DECLARED", "BUILT", "QEMU", "HARDWARE"];
const REQUIRED_KEYS: [&str; 5] = ["board", "link", "app", "network", "grade"];
const NETWORKS: [&str; 2] = ["zephyr-sockets", "lwip-mac"];
const HARDWARE_RECORD: [&str; 5] = ["record", "image_sha256", "verdict", "date", "by"];
const BUILD_LANE: &str = "Qzb";
const FIXTURE_ENTROPY: &str = "CONFIG_TEST_RANDOM_GENERATOR=y";
const COMPANION_KEYS: [&str; 4] = ["board", "app", "starts", "grade"];
const COMPANION_GRADES: [&str; 3] = ["DECLARED", "BUILT", "HARDWARE"];
const GRAMMAR_FILE: &str = "HARDWARE_VERDICT.md";
const BUILD_ONLY_MARKER: &str = "WZ-BUILD-VALUES-ONLY";
const BUILD_ONLY_NAMES: [&str; 2] = ["build_values", "build-values"];

static SHA256: LazyLock<Re> = LazyLock::new(|| Re::new(r"[0-9a-f]{64}", pyre::NONE));
static HASH_IN_TEXT: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"(?<![0-9a-f])[0-9a-f]{64}(?![0-9a-f])", pyre::NONE));
static DATE: LazyLock<Re> = LazyLock::new(|| Re::new(r"\d{4}-\d{2}-\d{2}", pyre::NONE));
static STEP_LINE: LazyLock<Re> = LazyLock::new(|| Re::new(r"^HW\.(\d+) ", pyre::M));
static STEP_HEAD: LazyLock<Re> = LazyLock::new(|| Re::new(r"HW\.(\d+) ", pyre::NONE));
static STEP_MARK: LazyLock<Re> = LazyLock::new(|| Re::new(r" - OK|FAIL", pyre::NONE));
const STEP_ITEM: &str = r"HW\.(\d+)(?: to HW\.(\d+))?";
static STEP_ITEM_RE: LazyLock<Re> = LazyLock::new(|| Re::new(STEP_ITEM, pyre::NONE));
static STEP_SCOPE: LazyLock<Re> =
    LazyLock::new(|| Re::new(&format!("{STEP_ITEM}(?: and {STEP_ITEM})*"), pyre::NONE));
static RUN_LAYER: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^run_layer\s+(\S+)\s+(\S+)\s+\|\|", pyre::M));
static HOSTED_LAYER: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"scripts/run-ci\.sh\s+--layer\s+(\w+)", pyre::NONE));
static RSOURCE: LazyLock<Re> = LazyLock::new(|| Re::new(r#"^rsource\s+"([^"]+)""#, pyre::M));
static KCONFIG_BACKEND: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^config\s+WZ_NET_BACKEND_([A-Z0-9_]+)", pyre::M));
static CONF_BACKEND: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^CONFIG_WZ_NET_BACKEND_([A-Z0-9_]+)=y", pyre::M));

// ---- Python's reading of a JSON value ------------------------------------------------------------

/// `bool(value)`, absent being `None`.
fn truthy(value: Option<&J>) -> bool {
    match value {
        None | Some(J::Null) => false,
        Some(J::Bool(b)) => *b,
        Some(J::Int(n)) => *n != 0,
        Some(J::Str(s)) => !s.is_empty(),
        Some(J::List(items)) => !items.is_empty(),
        Some(J::Dict(items)) => !items.is_empty(),
    }
}

/// `str(value)`.
fn s(value: Option<&J>) -> String {
    py::py_str(value)
}

/// `repr(value)`.
fn r(value: Option<&J>) -> String {
    value.map_or_else(|| "None".to_string(), py::py_repr)
}

/// The items of a list; none for any other value.
fn items(value: Option<&J>) -> &[J] {
    match value {
        Some(J::List(items)) => items,
        _ => &[],
    }
}

fn is(value: Option<&J>, text: &str) -> bool {
    value.and_then(J::as_str) == Some(text)
}

fn is_dict(value: Option<&J>) -> bool {
    matches!(value, Some(J::Dict(_)))
}

/// Zephyr's per-board settings file: `mps2/an385` -> `mps2_an385.conf`.
fn conf_name(board: &str) -> String {
    format!("{}.conf", board.replace('/', "_"))
}

/// `lane -> function`, from the dispatch block's `run_layer` lines.
fn registered_lanes(run_ci: &str) -> HashMap<String, String> {
    RUN_LAYER
        .finditer(run_ci)
        .iter()
        .map(|m| (m.g(1).to_string(), m.g(2).to_string()))
        .collect()
}

/// The text of shell function `name` and of every function of the script it calls, to a fixed
/// point (`function_closure`): a lane that runs a step as a leg of its ledger hands the command to
/// a helper (`_runci_leg app.boot -- _qz_boot_sentinel ...`), which is where QEMU starts. Each
/// function is read as bash reads it (`parse_shell`), without its comments, so a `}` in a
/// heredoc or a string does not end it and a comment starts nothing.
fn lane_text(defs: &ShellDefs, name: &str) -> String {
    function_closure(&defs.funcs, [name])
        .iter()
        .map(|f| defs.funcs[f].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Every layer a hosted job invokes through `run-ci.sh --layer X`.
fn hosted_layers(ci_yml: &str) -> HashSet<String> {
    HOSTED_LAYER
        .finditer(ci_yml)
        .iter()
        .map(|m| m.g(1).to_string())
        .collect()
}

/// The backends a text names, as `zephyr-sockets`-style names.
fn backends(re: &Re, text: &str) -> BTreeSet<String> {
    re.finditer(text)
        .iter()
        .map(|m| m.g(1).to_lowercase().replace('_', "-"))
        .collect()
}

fn conf_backends(text: &str) -> BTreeSet<String> {
    backends(&CONF_BACKEND, text)
}

/// The decimal steps in the order `sorted(..., key=int)` gives them.
fn by_number(a: &str, b: &str) -> std::cmp::Ordering {
    let digits = |s: &str| s.trim_start_matches('0').len();
    digits(a)
        .cmp(&digits(b))
        .then_with(|| a.trim_start_matches('0').cmp(b.trim_start_matches('0')))
        .then_with(|| a.cmp(b))
}

/// Step number -> whether the entry's text says that step held: a step's name followed, in the
/// same sentence, by ` - OK` or `FAIL`, and held when some sentence says OK and none says FAIL.
fn step_verdicts(text: &str) -> BTreeMap<String, bool> {
    let mut ok = BTreeSet::new();
    let mut failed = BTreeSet::new();
    let starts: Vec<usize> = STEP_HEAD.finditer(text).iter().map(|m| m.start()).collect();
    for (i, &start) in starts.iter().enumerate() {
        let end = starts.get(i + 1).copied().unwrap_or(text.len());
        let part = &text[start..end];
        let Some(head) = STEP_HEAD.match_(part) else {
            continue;
        };
        let ends = [". ", "\\n", "\", \"", "\"}"]
            .iter()
            .filter_map(|stop| part.find(stop))
            .min();
        let sentence = ends.map_or(part, |at| &part[..at]);
        if let Some(mark) = STEP_MARK.search(sentence) {
            let into = if mark.whole() == " - OK" {
                &mut ok
            } else {
                &mut failed
            };
            into.insert(head.g(1).to_string());
        }
    }
    ok.iter()
        .chain(failed.iter())
        .map(|n| (n.clone(), !failed.contains(n)))
        .collect()
}

/// The step numbers a row's record must name, and the findings about how the row chose them.
fn scoped_steps(
    label: &str,
    row: &J,
    published: &[String],
    witness: &J,
) -> (Vec<String>, Vec<String>) {
    let Some(scope) = row.get("verdict_steps").filter(|v| **v != J::Null) else {
        return (published.to_vec(), Vec::new());
    };
    let not_of_the_form = || {
        vec![format!(
            "{label}: verdict_steps {} is not of the form 'HW.<a> to HW.<b>' or 'HW.<a>', \
             alone or several joined by ' and '",
            py::py_repr(scope)
        )]
    };
    let Some(text) = scope
        .as_str()
        .filter(|text| STEP_SCOPE.fullmatch(text).is_some())
    else {
        return (published.to_vec(), not_of_the_form());
    };
    let mut wanted: Vec<String> = Vec::new();
    let mut previous_end: i64 = -1;
    for item in STEP_ITEM_RE.finditer(text) {
        let (Some(first), Some(last)) = (
            py::int(item.g(1)).filter(|_| item.g(1).is_ascii()),
            item.get(2)
                .map_or(py::int(item.g(1)), py::int)
                .filter(|_| item.get(2).unwrap_or("").is_ascii()),
        ) else {
            return (published.to_vec(), not_of_the_form());
        };
        if last < first {
            return (
                published.to_vec(),
                vec![format!(
                    "{label}: verdict_steps {} ends before it starts",
                    py_str(text)
                )],
            );
        }
        if first <= previous_end {
            return (
                published.to_vec(),
                vec![format!(
                    "{label}: verdict_steps {} is not in ascending order without overlap \
                     (HW.{first} does not come after HW.{previous_end}), so it has more than one \
                     spelling",
                    py_str(text)
                )],
            );
        }
        wanted.extend((first..=last).map(|n| n.to_string()));
        previous_end = last;
    }
    let mut out: Vec<String> = wanted
        .iter()
        .filter(|n| !published.contains(n))
        .map(|n| {
            format!(
                "{label}: verdict_steps names step HW.{n}, which {GRAMMAR_FILE} does not publish"
            )
        })
        .collect();
    let verdict = witness.get("verdict");
    let said_text = verdict.map_or_else(String::new, |v| s(Some(v)));
    let said = STEP_SCOPE.search(&said_text);
    if said.is_none_or(|said| said.whole() != text) {
        out.push(format!(
            "{label}: verdict_steps {} is not the steps the witness's verdict text {} opens with \
             -- the row and its record must name the same steps",
            py_str(text),
            r(verdict)
        ));
    }
    (wanted, out)
}

/// Whether a row or companion is HARDWARE or cites a hardware record.
fn claims_hardware(item: &J) -> bool {
    is(item.get("grade"), "HARDWARE")
        || matches!(item.get("witness"), Some(w @ J::Dict(_)) if w.get("record").is_some())
}

// ---- The tree ----------------------------------------------------------------------------------

/// The tree the table is read against: its files and its ledger, read once.
struct Tree<'a> {
    corpus: &'a Corpus,
    root: &'a Path,
    entries: OnceCell<Result<Entries, String>>,
}

impl<'a> Tree<'a> {
    fn new(corpus: &'a Corpus, root: &'a Path) -> Tree<'a> {
        Tree {
            corpus,
            root,
            entries: OnceCell::new(),
        }
    }

    fn is_file(&self, path: &str) -> bool {
        self.corpus.file(&normpath(path)).is_some()
    }

    /// `path.read_text()`, or none when it is not a file.
    fn text(&self, path: &str) -> Option<String> {
        let file = self.corpus.file(&normpath(path))?;
        let bytes = file.bytes().ok()?;
        Some(universal_newlines(&decode_replace(bytes)))
    }

    /// The names of the `*.conf` files directly in `dir`, sorted; none when it is no directory.
    fn confs(&self, dir: &str) -> Vec<String> {
        let prefix = format!("{}/", normpath(dir));
        let mut names: Vec<String> = self
            .corpus
            .files_in(&[format!("{prefix}*.conf")])
            .filter_map(|f| f.path().strip_prefix(prefix.as_str()))
            .filter(|name| !name.contains('/') && name.ends_with(".conf"))
            .map(str::to_string)
            .collect();
        names.sort();
        names
    }

    /// `path` and every file it `rsource`s, transitively, as one text.
    fn kconfig_tree_text(&self, path: &str) -> String {
        let mut seen: HashSet<String> = HashSet::new();
        let mut parts: Vec<String> = Vec::new();
        let mut todo = vec![normpath(path)];
        while let Some(current) = todo.pop() {
            if seen.contains(&current) {
                continue;
            }
            let Some(text) = self.text(&current) else {
                continue;
            };
            seen.insert(current.clone());
            let parent = dirname(&current);
            for m in RSOURCE.finditer(&text) {
                todo.push(normpath(&format!("{parent}/{}", m.g(1))));
            }
            parts.push(text);
        }
        parts.join("\n")
    }

    /// The `WZ_NET_BACKEND_*` choices the app's Kconfig tree defines.
    fn kconfig_backends(&self, app: &str) -> BTreeSet<String> {
        let text = self.kconfig_tree_text(&format!("deploy/{app}/Kconfig"));
        backends(&KCONFIG_BACKEND, &text)
    }

    /// The step numbers `deploy/<app>/HARDWARE_VERDICT.md` publishes, or none when the app
    /// publishes no grammar.
    fn grammar_steps(&self, app: &str) -> Option<Vec<String>> {
        let text = self.text(&format!("deploy/{app}/{GRAMMAR_FILE}"))?;
        let found: BTreeSet<String> = STEP_LINE
            .finditer(&text)
            .iter()
            .map(|m| m.g(1).to_string())
            .collect();
        let mut steps: Vec<String> = found.into_iter().collect();
        steps.sort_by(|a, b| by_number(a, b));
        Some(steps)
    }

    /// The text of the changelog entry `record` names, as the gate reads a record (the entry's
    /// JSON), or none when the store has no such entry.
    fn record_text(&self, record: Option<&J>) -> Result<Option<String>, String> {
        let Some(id) = record.and_then(J::as_str) else {
            return Ok(None);
        };
        let entries = self
            .entries
            .get_or_init(|| changelog_entries(self.corpus, self.root))
            .as_ref()
            .map_err(Clone::clone)?;
        let how = Dump {
            sort_keys: false,
            ensure_ascii: false,
            indent: None,
            compact: false,
        };
        Ok(entry(entries, id).map(|e| py::dumps(e, how)))
    }

    /// Whether the overlay at `path` is one of made-up build values: its name says so, or the
    /// comment block that opens it carries the marker.
    fn build_only_overlay(&self, path: &str) -> bool {
        let name = py::basename(path);
        if BUILD_ONLY_NAMES.iter().any(|token| name.contains(token)) {
            return true;
        }
        let text = self.text(path).unwrap_or_default();
        for line in py::splitlines(&text) {
            let stripped = py::strip(line);
            if stripped.is_empty() {
                continue;
            }
            if !stripped.starts_with('#') {
                return false;
            }
            if stripped.contains(BUILD_ONLY_MARKER) {
                return true;
            }
        }
        false
    }

    /// The finding for each build-only overlay a hardware-claiming `item` lists.
    fn build_only_findings(&self, label: &str, item: &J, app_dir: &str) -> Vec<String> {
        if !claims_hardware(item) {
            return Vec::new();
        }
        items(item.get("conf_overlay"))
            .iter()
            .filter(|extra| {
                let path = format!("{app_dir}/{}", s(Some(*extra)));
                self.is_file(&path) && self.build_only_overlay(&path)
            })
            .map(|extra| {
                format!(
                    "{label}: claims hardware but lists conf_overlay {}, which is of made-up build \
                     values ({BUILD_ONLY_MARKER}): an image configured with values nobody chose \
                     is not what a lab ran",
                    py::py_repr(extra)
                )
            })
            .collect()
    }

    /// The findings about one HARDWARE witness; `steps` are the grammar's step numbers for a
    /// row's app, none for a companion.
    fn check_record(
        &self,
        label: &str,
        witness: &J,
        steps: Option<&[String]>,
    ) -> Result<Vec<String>, String> {
        let absent: Vec<&str> = HARDWARE_RECORD
            .iter()
            .copied()
            .filter(|k| !truthy(witness.get(k)))
            .collect();
        if !absent.is_empty() {
            return Ok(vec![format!(
                "{label}: HARDWARE record lacks {}",
                py_str_list(&absent)
            )]);
        }
        let mut out = Vec::new();
        let hash = witness.get("image_sha256");
        if !hash
            .and_then(J::as_str)
            .is_some_and(|h| SHA256.fullmatch(h).is_some())
        {
            out.push(format!(
                "{label}: image_sha256 {} is not 64 lowercase hex digits",
                r(hash)
            ));
        }
        let date = witness.get("date");
        if !date
            .and_then(J::as_str)
            .is_some_and(|d| DATE.fullmatch(d).is_some())
        {
            out.push(format!("{label}: date {} is not YYYY-MM-DD", r(date)));
        }
        let record = witness.get("record");
        let Some(text) = self.record_text(record)? else {
            out.push(format!(
                "{label}: HARDWARE record {} is not a changelog entry in the store -- a record \
                 with no entry is a claim with no witness",
                r(record)
            ));
            return Ok(out);
        };
        if !text.contains(&s(hash)) {
            out.push(format!(
                "{label}: image_sha256 does not appear in the text of {} -- the table names an \
                 image the record never mentions",
                r(record)
            ));
        }
        if let Some(steps) = steps {
            let held = step_verdicts(&text);
            for n in steps {
                match held.get(n) {
                    None => out.push(format!("{label}: {} never names step HW.{n}", r(record))),
                    Some(false) => out.push(format!(
                        "{label}: {} does not say HW.{n} held (OK)",
                        r(record)
                    )),
                    Some(true) => {}
                }
            }
        }
        Ok(out)
    }

    /// The findings about the pair a HARDWARE row's record holds.
    fn pair_findings(
        &self,
        label: &str,
        row: &J,
        app: &J,
        comp: &J,
    ) -> Result<Vec<String>, String> {
        let (Some(row_w @ J::Dict(_)), Some(comp_w @ J::Dict(_))) =
            (row.get("witness"), comp.get("witness"))
        else {
            return Ok(Vec::new());
        };
        let own = row_w.get("image_sha256");
        let Some(want) = comp_w
            .get("image_sha256")
            .and_then(J::as_str)
            .filter(|w| SHA256.fullmatch(w).is_some())
        else {
            return Ok(Vec::new());
        };
        let app_r = py::py_repr(app);
        if is(own, want) {
            return Ok(vec![format!(
                "{label}: its image_sha256 is the image_sha256 of {app_r} -- one image cannot be \
                 both halves of the pair that ran"
            )]);
        }
        let Some(text) = self.record_text(row_w.get("record"))? else {
            return Ok(Vec::new());
        };
        let named: BTreeSet<String> = HASH_IN_TEXT
            .finditer(&text)
            .iter()
            .map(|m| m.whole().to_string())
            .collect();
        if named.contains(want) {
            return Ok(Vec::new());
        }
        let record = r(row_w.get("record"));
        let others: Vec<&String> = named.iter().filter(|h| !is(own, h)).collect();
        if !others.is_empty() {
            return Ok(vec![format!(
                "{label}: {record} names image hash(es) {} besides the row's own, and not the \
                 image hash of {app_r} ({want}) -- the pair it records ran with an image the \
                 table does not list as {app_r}",
                py_str_list(&others)
            )]);
        }
        Ok(vec![format!(
            "{label}: {record} never names the image hash of {app_r} ({want}) -- the record says \
             which {app_r} image the row ran with, and the table lists that one"
        )])
    }

    /// The findings about `companions` and the rows' `requires`.
    fn check_companions(
        &self,
        table: &J,
        rows: &[J],
        lanes: &HashMap<String, String>,
        hosted: &HashSet<String>,
    ) -> Result<Vec<String>, String> {
        let companions: &[J] = match table.get("companions") {
            None => &[],
            Some(J::List(items)) => items,
            Some(_) => return Ok(vec![format!("{TABLE}: companions must be a list")]),
        };
        let mut out = Vec::new();
        let good_rows: Vec<&J> = rows.iter().filter(|r| is_dict(Some(*r))).collect();
        let row_boards: Vec<&J> = good_rows
            .iter()
            .filter_map(|r| r.get("board").filter(|b| truthy(Some(*b))))
            .collect();
        let mut listed: Vec<&J> = Vec::new();
        let mut seen: Vec<(&J, &J)> = Vec::new();
        for (n, c) in companions.iter().enumerate() {
            if !is_dict(Some(c)) {
                out.push(format!("companion {n}: not an object"));
                continue;
            }
            let label = format!(
                "companion {n} ({} / {})",
                s(c.get("board")),
                s(c.get("app"))
            );
            let missing: Vec<&str> = COMPANION_KEYS
                .iter()
                .copied()
                .filter(|k| !truthy(c.get(k)))
                .collect();
            if !missing.is_empty() {
                out.push(format!("{label}: missing {}", py_str_list(&missing)));
                continue;
            }
            let (board, app, starts, grade) = (
                c.get("board").unwrap_or(&J::Null),
                c.get("app").unwrap_or(&J::Null),
                c.get("starts").unwrap_or(&J::Null),
                c.get("grade").unwrap_or(&J::Null),
            );
            if seen.contains(&(board, app)) {
                out.push(format!("{label}: the (board, app) pair is not unique"));
            }
            seen.push((board, app));
            let app_dir = format!("deploy/{}", s(Some(app)));
            if !self.is_file(&format!("{app_dir}/CMakeLists.txt")) {
                out.push(format!("{label}: {app_dir}/CMakeLists.txt does not exist"));
            }
            if !row_boards.contains(&starts) {
                out.push(format!(
                    "{label}: starts {}, which no row of {TABLE} is for -- a companion of an image \
                     nobody grades",
                    py::py_repr(starts)
                ));
            }
            let witness = c.get("witness");
            let Some(grade) = grade.as_str().filter(|g| COMPANION_GRADES.contains(g)) else {
                out.push(format!(
                    "{label}: grade {} is not one of {}",
                    py::py_repr(grade),
                    py_tuple(&COMPANION_GRADES)
                ));
                continue;
            };
            listed.push(c);
            out.extend(self.build_only_findings(&label, c, &app_dir));
            if grade == "DECLARED" {
                if truthy(witness) {
                    out.push(format!(
                        "{label}: DECLARED carries a witness, which the grade does not make"
                    ));
                }
                continue;
            }
            if grade == "BUILT" {
                if !(is_dict(witness) && is(witness.and_then(|w| w.get("lane")), BUILD_LANE)) {
                    out.push(format!(
                        "{label}: BUILT's witness lane must be {BUILD_LANE}"
                    ));
                }
            } else {
                let none = J::Dict(Vec::new());
                let witness = witness.filter(|w| is_dict(Some(w))).unwrap_or(&none);
                out.extend(self.check_record(&label, witness, None)?);
            }
            if !lanes.contains_key(BUILD_LANE) {
                out.push(format!(
                    "{label}: Layer {BUILD_LANE} is not registered in {RUN_CI}"
                ));
            }
            if !hosted.contains(BUILD_LANE) {
                out.push(format!(
                    "{label}: no hosted job in {CI_YML} runs --layer {BUILD_LANE}"
                ));
            }
        }
        for row in good_rows {
            let label = format!("row ({} / {})", s(row.get("board")), s(row.get("link")));
            let needs: &[J] = match row.get("requires") {
                None => &[],
                Some(J::List(items)) => items,
                Some(_) => {
                    out.push(format!("{label}: requires must be a list"));
                    continue;
                }
            };
            let board = row.get("board");
            let row_grade = row.get("grade").and_then(J::as_str);
            for app in needs {
                let comp = listed.iter().copied().find(|c| {
                    c.get("app") == Some(app) && c.get("starts") == Some(board.unwrap_or(&J::Null))
                });
                let Some(comp) = comp else {
                    out.push(format!(
                        "{label}: requires {}, which no companion in {TABLE} starts for {}",
                        py::py_repr(app),
                        s(board)
                    ));
                    continue;
                };
                let rank = |g: &str| GRADES.iter().position(|x| *x == g);
                let comp_grade = comp.get("grade").and_then(J::as_str).unwrap_or("");
                match row_grade.and_then(rank) {
                    Some(row_rank) if rank(comp_grade).is_some_and(|c| c < row_rank) => {
                        out.push(format!(
                            "{label}: is {} but requires {}, which is only {comp_grade} -- a row's \
                             claim goes no higher than the lowest grade of what it runs with",
                            row_grade.unwrap_or(""),
                            py::py_repr(app)
                        ));
                    }
                    _ if row_grade == Some("HARDWARE") => {
                        out.extend(self.pair_findings(&label, row, app, comp)?);
                    }
                    _ => {}
                }
            }
        }
        Ok(out)
    }

    /// The findings for `table` against the tree; empty is clean. Err when the ledger a record
    /// is read from cannot be read.
    fn check(&self, table: &J) -> Result<Vec<String>, String> {
        let mut out = Vec::new();
        if table.get("schema") != Some(&J::Int(1)) {
            out.push(format!(
                "{TABLE}: schema must be 1, found {}",
                r(table.get("schema"))
            ));
        }
        if table.get("grades") != Some(&J::strs(GRADES)) {
            out.push(format!(
                "{TABLE}: grades must be exactly {} in that order",
                py_str_list(&GRADES)
            ));
        }
        let rows: &[J] = match table.get("rows") {
            Some(J::List(rows)) if !rows.is_empty() => rows,
            _ => {
                out.push(format!(
                    "{TABLE}: no rows -- a table with no population grades nothing"
                ));
                return Ok(out);
            }
        };
        let run_ci = self.text(RUN_CI).unwrap_or_default();
        let ci_yml = self.text(CI_YML).unwrap_or_default();
        let lanes = registered_lanes(&run_ci);
        let functions = parse_shell(&run_ci);
        let hosted = hosted_layers(&ci_yml);

        let mut seen: Vec<[&J; 3]> = Vec::new();
        let mut rows_by_conf: Vec<((String, String), Vec<&J>)> = Vec::new();
        for (n, row) in rows.iter().enumerate() {
            if !is_dict(Some(row)) {
                out.push(format!("row {n}: not an object"));
                continue;
            }
            let label = format!(
                "row {n} ({} / {} / {})",
                s(row.get("board")),
                s(row.get("link")),
                s(row.get("app"))
            );
            let missing: Vec<&str> = REQUIRED_KEYS
                .iter()
                .copied()
                .filter(|k| !truthy(row.get(k)))
                .collect();
            if !missing.is_empty() {
                out.push(format!("{label}: missing {}", py_str_list(&missing)));
                continue;
            }
            let field = |key: &str| row.get(key).unwrap_or(&J::Null);
            let key = [field("board"), field("link"), field("app")];
            if seen.contains(&key) {
                out.push(format!(
                    "{label}: the (board, link, app) triple is not unique"
                ));
            }
            seen.push(key);
            let Some(grade) = field("grade").as_str().filter(|g| GRADES.contains(g)) else {
                out.push(format!(
                    "{label}: unknown grade {}",
                    py::py_repr(field("grade"))
                ));
                continue;
            };
            let app = s(Some(field("app")));
            let app_dir = format!("deploy/{app}");
            if !self.is_file(&format!("{app_dir}/CMakeLists.txt")) {
                out.push(format!("{label}: {app_dir}/CMakeLists.txt does not exist"));
            }
            for kind in ["conf_overlay", "dtc_overlay"] {
                for extra in items(row.get(kind)) {
                    if !self.is_file(&format!("{app_dir}/{}", s(Some(extra)))) {
                        out.push(format!(
                            "{label}: {kind} {} is not a file under {app_dir}/ -- Layer \
                             {BUILD_LANE} would build the row without it",
                            py::py_repr(extra)
                        ));
                    }
                }
            }
            out.extend(self.build_only_findings(&label, row, &app_dir));
            let conf_key = (app.clone(), conf_name(&s(Some(field("board")))));
            match rows_by_conf.iter_mut().find(|(k, _)| *k == conf_key) {
                Some((_, owners)) => owners.push(row),
                None => rows_by_conf.push((conf_key, vec![row])),
            }

            let network = field("network");
            match network.as_str().filter(|n| NETWORKS.contains(n)) {
                None => out.push(format!(
                    "{label}: network {} is not one of {}",
                    py::py_repr(network),
                    py_tuple(&NETWORKS)
                )),
                Some(network) => {
                    let offered = self.kconfig_backends(&app);
                    if !offered.is_empty() && !offered.contains(network) {
                        let offered: Vec<&String> = offered.iter().collect();
                        out.push(format!(
                            "{label}: network {} is not among the backends {app_dir}/Kconfig \
                             defines ({})",
                            py_str(network),
                            py_str_list(&offered)
                        ));
                    }
                    if offered.is_empty() && network != "zephyr-sockets" {
                        out.push(format!(
                            "{label}: {app_dir}/Kconfig, with what it rsources, defines no network \
                             backend choice, so the only network it can have is 'zephyr-sockets'"
                        ));
                    }
                }
            }

            let mut witness = row.get("witness").cloned().unwrap_or(J::Null);
            if grade == "DECLARED" {
                if truthy(Some(&witness)) {
                    out.push(format!(
                        "{label}: DECLARED carries a witness, which the grade does not make"
                    ));
                }
            } else if !(is_dict(Some(&witness)) && truthy(Some(&witness))) {
                out.push(format!("{label}: {grade} needs a witness"));
                witness = J::Dict(Vec::new());
            }
            if grade == "BUILT" || grade == "HARDWARE" {
                if !truthy(row.get("rust_target")) {
                    out.push(format!(
                        "{label}: {grade} needs rust_target (Layer {BUILD_LANE} reads its \
                         toolchain from it)"
                    ));
                }
                if !lanes.contains_key(BUILD_LANE) {
                    out.push(format!(
                        "{label}: Layer {BUILD_LANE} is not registered in {RUN_CI}"
                    ));
                }
                if !hosted.contains(BUILD_LANE) {
                    out.push(format!(
                        "{label}: no hosted job in {CI_YML} runs --layer {BUILD_LANE}"
                    ));
                }
            }
            if grade == "BUILT" && !is(witness.get("lane"), BUILD_LANE) {
                out.push(format!(
                    "{label}: BUILT's witness lane must be {BUILD_LANE}"
                ));
            }
            if grade == "QEMU" {
                let (lane, machine) = (witness.get("lane"), witness.get("qemu_machine"));
                if !truthy(lane) || !truthy(machine) {
                    out.push(format!(
                        "{label}: QEMU needs witness.lane and witness.qemu_machine"
                    ));
                } else {
                    let name = lane.and_then(J::as_str).unwrap_or("");
                    match lanes
                        .get(name)
                        .filter(|_| lane.and_then(J::as_str).is_some())
                    {
                        None => out.push(format!(
                            "{label}: lane {} is not registered in {RUN_CI}",
                            s(lane)
                        )),
                        Some(_) if !hosted.contains(name) => out.push(format!(
                            "{label}: no hosted job in {CI_YML} runs --layer {name}"
                        )),
                        Some(function) => match &functions {
                            Err(unread) => out.push(format!(
                                "{label}: lane {name} ({function}) cannot be read in {RUN_CI}: {}",
                                unread.0
                            )),
                            Ok(defs) => {
                                let machine = s(machine);
                                let body = lane_text(defs, function);
                                let boots = Re::new(
                                    &format!(r"(?:-machine|-M)\s+{}\b", pyre::escape(&machine)),
                                    pyre::NONE,
                                );
                                if boots.search(&body).is_none() {
                                    out.push(format!(
                                        "{label}: lane {name} ({function}) never starts QEMU \
                                         with -machine {machine}"
                                    ));
                                }
                            }
                        },
                    }
                }
            }
            if grade == "HARDWARE" {
                let steps = match self.grammar_steps(&app) {
                    None => {
                        out.push(format!(
                            "{label}: HARDWARE but {app_dir}/{GRAMMAR_FILE} does not exist -- \
                             there is no verdict grammar the record could have satisfied"
                        ));
                        None
                    }
                    Some(steps) if steps.is_empty() => {
                        out.push(format!(
                            "{app_dir}/{GRAMMAR_FILE}: names no step (a line starting `HW.<n> `), \
                             so it grades nothing"
                        ));
                        Some(steps)
                    }
                    Some(published) => {
                        let (wanted, findings) = scoped_steps(&label, row, &published, &witness);
                        out.extend(findings);
                        Some(wanted)
                    }
                };
                out.extend(self.check_record(&label, &witness, steps.as_deref())?);
            }
        }

        // The settings files and the table, both ways.
        let apps: BTreeSet<String> = rows
            .iter()
            .filter(|row| is_dict(Some(*row)) && truthy(row.get("app")))
            .map(|row| s(row.get("app")))
            .collect();
        let no_owners: Vec<&J> = Vec::new();
        for app in &apps {
            for conf in self.confs(&format!("deploy/{app}/boards")) {
                let owners = rows_by_conf
                    .iter()
                    .find(|((a, name), _)| a == app && *name == conf)
                    .map_or(&no_owners, |(_, owners)| owners);
                let at = format!("deploy/{app}/boards/{conf}");
                if owners.is_empty() {
                    out.push(format!(
                        "{at}: configures a board no row of {TABLE} declares for {app}"
                    ));
                    continue;
                }
                let text = self.text(&at).unwrap_or_default();
                if text.contains(FIXTURE_ENTROPY) {
                    for row in owners {
                        let grade = row.get("grade").and_then(J::as_str).unwrap_or("");
                        if grade == "BUILT" || grade == "HARDWARE" {
                            out.push(format!(
                                "{at}: sets {FIXTURE_ENTROPY} but the row {} / {} is {grade} -- \
                                 predictable cookie nonces and signing key on a board that claims \
                                 support",
                                s(row.get("board")),
                                s(row.get("link"))
                            ));
                        }
                    }
                }
                let board_chosen = conf_backends(&text);
                for row in owners {
                    let mut chosen = board_chosen.clone();
                    for extra in items(row.get("conf_overlay")) {
                        let path = format!("deploy/{}/{}", s(row.get("app")), s(Some(extra)));
                        if let Some(overlay) = self.text(&path) {
                            let picked = conf_backends(&overlay);
                            if !picked.is_empty() {
                                chosen = picked;
                            }
                        }
                    }
                    let network = s(row.get("network"));
                    if !chosen.is_empty() && !chosen.contains(&network) {
                        let chosen: Vec<&String> = chosen.iter().collect();
                        out.push(format!(
                            "{at}: selects {} but the row {} / {} says {}",
                            py_str_list(&chosen),
                            s(row.get("board")),
                            s(row.get("link")),
                            r(row.get("network"))
                        ));
                    }
                }
            }
        }
        for ((app, name), owners) in &rows_by_conf {
            for row in owners {
                if is(row.get("network"), "lwip-mac") && !is(row.get("grade"), "DECLARED") {
                    let board = s(row.get("board"));
                    let selects = self
                        .text(&format!("deploy/{app}/boards/{}", conf_name(&board)))
                        .is_some_and(|text| conf_backends(&text).contains("lwip-mac"));
                    if !selects {
                        out.push(format!(
                            "row {board} / {}: network lwip-mac but deploy/{app}/boards/{name} \
                             does not select CONFIG_WZ_NET_BACKEND_LWIP_MAC=y",
                            s(row.get("link"))
                        ));
                    }
                }
            }
        }
        out.extend(self.check_companions(table, rows, &lanes, &hosted)?);
        Ok(out)
    }
}

/// The rows and companions Layer Qzb builds, as the lane reads them: seven tab-separated fields.
fn build_rows(table: &J) -> Vec<String> {
    let built = |item: &&J| {
        item.get("grade")
            .and_then(J::as_str)
            .is_some_and(|g| g == "BUILT" || g == "HARDWARE")
    };
    let joined = |item: &J, key: &str| {
        items(item.get(key))
            .iter()
            .map(|v| s(Some(v)))
            .collect::<Vec<_>>()
            .join(";")
    };
    let or_dash = |text: String| {
        if text.is_empty() {
            "-".to_string()
        } else {
            text
        }
    };
    let mut lines = Vec::new();
    for row in items(table.get("rows")).iter().filter(built) {
        lines.push(
            [
                s(row.get("board")),
                s(row.get("app")),
                s(row.get("rust_target")),
                s(row.get("link")),
                "-".to_string(),
                or_dash(joined(row, "conf_overlay")),
                joined(row, "dtc_overlay"),
            ]
            .join("\t"),
        );
    }
    for c in items(table.get("companions")).iter().filter(built) {
        lines.push(
            [
                s(c.get("board")),
                s(c.get("app")),
                "-".to_string(),
                "companion".to_string(),
                s(c.get("starts")),
                or_dash(joined(c, "conf_overlay")),
                joined(c, "dtc_overlay"),
            ]
            .join("\t"),
        );
    }
    lines
}

/// The script's `main` over the tree at `root`.
fn run(corpus: &Corpus, root: &Path, argv: &[String]) -> Report {
    let mut report = Report::default();
    if argv == ["--selftest"] {
        return selftest();
    }
    let table = match corpus.file(TABLE) {
        None => Err(format!(
            "[Errno 2] No such file or directory: '{}'",
            root.join(TABLE).display()
        )),
        Some(file) => file
            .bytes()
            .map_err(|e| e.to_string())
            .and_then(py::json_loads)
            .map(|v| J::from_serde(&v)),
    };
    let table = match table {
        Ok(table) => table,
        Err(e) => {
            report.out(format!("zephyr-board-table: cannot read {TABLE}: {e}"));
            report.code = 2;
            return report;
        }
    };
    let tree = Tree::new(corpus, root);
    let build = argv == ["--build-rows"];
    if !build && !argv.is_empty() {
        report.out(format!(
            "zephyr-board-table: unknown argument {}; use --selftest or --build-rows",
            py_str(&argv[0])
        ));
        report.code = 2;
        return report;
    }
    let findings = match tree.check(&table) {
        Ok(findings) => findings,
        Err(e) => {
            return Report::refused(format!(
                "zephyr-board-table: the ledger cannot be read: {e}"
            ))
        }
    };
    if build {
        if !findings.is_empty() {
            for line in &findings {
                report.err(format!("zephyr-board-table: {line}"));
            }
            report.code = 1;
            return report;
        }
        for line in build_rows(&table) {
            report.out(line);
        }
        return report;
    }
    if !findings.is_empty() {
        report.out(format!(
            "zephyr-board-table: FAIL -- {} finding(s)",
            findings.len()
        ));
        for line in &findings {
            report.out(format!("  {line}"));
        }
        report.code = 1;
        return report;
    }
    let rows = items(table.get("rows"));
    let by: Vec<String> = GRADES
        .iter()
        .map(|g| {
            let n = rows.iter().filter(|r| is(r.get("grade"), g)).count();
            format!("{n} {g}")
        })
        .collect();
    report.out(format!(
        "zephyr-board-table: OK -- {} row(s): {}",
        rows.len(),
        by.join(", ")
    ));
    report
}

// ---- The selftest: every refusal arm on its fixture ---------------------------------------------

/// A fixture tree: path -> text.
type Files = BTreeMap<String, String>;

const FIX_RUN_CI: &str = "layer_qz_boot() {
    qemu-system-arm -cpu cortex-m3 -machine mps2-an385 -nographic
}
layer_qzb_matrix() {
    :
}
run_layer Qz layer_qz_boot || overall=1
run_layer Qzb layer_qzb_matrix || overall=1
";
/// The QEMU lane as a ledger runs it: the boot is a leg whose helper starts QEMU.
const FIX_RUN_CI_HELPER: &str = "_qz_boot_leg() {
    qemu-system-arm -cpu cortex-m3 -machine mps2-an385 -nographic
}
layer_qz_boot() {
    _runci_leg app.boot -- _qz_boot_leg
}
layer_qzb_matrix() {
    :
}
run_layer Qz layer_qz_boot || overall=1
run_layer Qzb layer_qzb_matrix || overall=1
";
/// CONTROL: the same helper, which the lane never calls.
const FIX_RUN_CI_UNCALLED: &str = "_qz_boot_leg() {
    qemu-system-arm -cpu cortex-m3 -machine mps2-an385 -nographic
}
layer_qz_boot() {
    :
}
layer_qzb_matrix() {
    :
}
run_layer Qz layer_qz_boot || overall=1
run_layer Qzb layer_qzb_matrix || overall=1
";
/// A lane whose body holds a `}` in column 0 inside a heredoc before the line that boots QEMU:
/// the function ends at its own closing brace, not at that one.
const FIX_RUN_CI_HEREDOC: &str = "layer_qz_boot() {
    cat <<EOF
}
EOF
    qemu-system-arm -cpu cortex-m3 -machine mps2-an385 -nographic
}
layer_qzb_matrix() {
    :
}
run_layer Qz layer_qz_boot || overall=1
run_layer Qzb layer_qzb_matrix || overall=1
";
/// The same `}` inside a quoted string that spans two lines.
const FIX_RUN_CI_STRING: &str = "layer_qz_boot() {
    echo \"
}\"
    qemu-system-arm -cpu cortex-m3 -machine mps2-an385 -nographic
}
layer_qzb_matrix() {
    :
}
run_layer Qz layer_qz_boot || overall=1
run_layer Qzb layer_qzb_matrix || overall=1
";
/// The machine named only in a comment of the lane, which starts nothing.
const FIX_RUN_CI_COMMENT: &str = "layer_qz_boot() {
    :
    # qemu-system-arm -cpu cortex-m3 -machine mps2-an385 -nographic
}
layer_qzb_matrix() {
    :
}
run_layer Qz layer_qz_boot || overall=1
run_layer Qzb layer_qzb_matrix || overall=1
";
const FIX_CI: &str =
    "run: bash scripts/run-ci.sh --layer Qz\nrun: bash scripts/run-ci.sh --layer Qzb\n";
const FIX_KCONFIG: &str = concat!(
    "choice WZ_NET_BACKEND\n",
    "config WZ_NET_BACKEND_ZEPHYR_SOCKETS\n\tbool\n",
    "config WZ_NET_BACKEND_LWIP_MAC\n\tbool\n",
    "endchoice\n",
);

/// A JSON value written as JSON.
fn j(text: &str) -> J {
    J::from_serde(&py::json_loads(text.as_bytes()).expect("a fixture is JSON"))
}

const GOOD_TABLE: &str = r#"{
    "schema": 1,
    "grades": ["DECLARED", "BUILT", "QEMU", "HARDWARE"],
    "rows": [
        {"board": "mps2/an385", "link": "eth", "app": "adm",
         "network": "zephyr-sockets", "rust_target": "thumbv7m-none-eabi",
         "grade": "QEMU", "witness": {"lane": "Qz", "qemu_machine": "mps2-an385"}},
        {"board": "real/board", "link": "rmii", "app": "adm",
         "network": "lwip-mac", "rust_target": "thumbv7em-none-eabihf",
         "grade": "BUILT", "witness": {"lane": "Qzb"},
         "conf_overlay": ["extra.conf"], "dtc_overlay": ["x.overlay"],
         "requires": ["launch"]},
        {"board": "other/board", "link": "t1s", "app": "adm",
         "network": "lwip-mac", "grade": "DECLARED"}
    ],
    "companions": [
        {"board": "real/board-m0p", "app": "launch", "starts": "real/board",
         "grade": "BUILT", "witness": {"lane": "Qzb"}}
    ]
}"#;

fn good_table() -> J {
    j(GOOD_TABLE)
}

/// The value at `path` (keys, and list indexes written as numbers).
fn at<'v>(value: &'v mut J, path: &[&str]) -> &'v mut J {
    let mut here = value;
    for key in path {
        here = match here {
            J::Dict(items) => items
                .iter_mut()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v)
                .expect("a fixture key"),
            J::List(items) => &mut items[key.parse::<usize>().expect("a fixture index")],
            _ => panic!("a fixture path through a scalar"),
        };
    }
    here
}

/// `d.pop(key)`.
fn pop(value: &mut J, key: &str) {
    if let J::Dict(items) = value {
        items.retain(|(k, _)| k != key);
    }
}

/// `d[key].append(d[key][index])`.
fn append_copy(value: &mut J, key: &str, index: usize) {
    if let J::List(list) = at(value, &[key]) {
        let copy = list[index].clone();
        list.push(copy);
    }
}

/// The fixture tree, with `entries` as the store's changelog.
fn fixture_tree(entries: Option<&J>) -> Files {
    let mut files = Files::new();
    let mut put = |path: &str, text: &str| {
        files.insert(path.to_string(), text.to_string());
    };
    put(RUN_CI, FIX_RUN_CI);
    put(CI_YML, FIX_CI);
    put("deploy/adm/CMakeLists.txt", "project(x)\n");
    put("deploy/adm/Kconfig", FIX_KCONFIG);
    put(
        "deploy/adm/boards/mps2_an385.conf",
        "CONFIG_TEST_RANDOM_GENERATOR=y\nCONFIG_WZ_NET_BACKEND_ZEPHYR_SOCKETS=y\n",
    );
    put(
        "deploy/adm/boards/real_board.conf",
        "CONFIG_WZ_NET_BACKEND_LWIP_MAC=y\n",
    );
    put("deploy/adm/extra.conf", "CONFIG_X=y\n");
    put(
        "deploy/adm/sock.conf",
        "CONFIG_WZ_NET_BACKEND_LWIP_MAC=n\nCONFIG_WZ_NET_BACKEND_ZEPHYR_SOCKETS=y\n",
    );
    put("deploy/adm/x.overlay", "/ { };\n");
    put(
        "deploy/adm/HARDWARE_VERDICT.md",
        "```\nHW.0 the console says who\nHW.1 GET before the write\nHW.2 the stack\n```\n",
    );
    put("deploy/launch/CMakeLists.txt", "project(y)\n");
    let store = J::Dict(vec![(
        "changelog_entries".to_string(),
        entries.cloned().unwrap_or(J::Dict(Vec::new())),
    )]);
    put(
        "docs/.atomic/workspace.atomic.json",
        &py::dumps(&store, Dump::DEFAULT),
    );
    files
}

/// A change to the fixture tree.
type Mutate = fn(&mut Files);

fn set(files: &mut Files, path: &str, text: &str) {
    files.insert(path.to_string(), text.to_string());
}

const APP_HASH: &str = "abababababababababababababababababababababababababababababababab";
const LAUNCH_HASH: &str = "cdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcd";
const POOL_HASH: &str = "1212121212121212121212121212121212121212121212121212121212121212";
const OTHER_LAUNCH: &str = "efefefefefefefefefefefefefefefefefefefefefefefefefefefefefefefef";

/// The first run of a pair: a HARDWARE row and the HARDWARE companion it requires, both citing
/// one entry.
fn hardware_table() -> J {
    let mut t = good_table();
    let row = at(&mut t, &["rows", "1"]);
    row.set("grade", J::s("HARDWARE"));
    row.set(
        "witness",
        j(&format!(
            r#"{{"record": "Round 9", "image_sha256": "{APP_HASH}", "verdict": "HW.0 to HW.2 OK",
                "date": "2026-10-08", "by": "the lab session"}}"#
        )),
    );
    let comp = at(&mut t, &["companions", "0"]);
    comp.set("grade", J::s("HARDWARE"));
    comp.set(
        "witness",
        j(&format!(
            r#"{{"record": "Round 9", "image_sha256": "{LAUNCH_HASH}",
                "verdict": "started the image", "date": "2026-10-08", "by": "the lab session"}}"#
        )),
    );
    t
}

/// An entry whose text holds both images' hashes and `sentences` (every step OK by default).
fn entry_of(sentences: Option<&str>, extra: &str) -> J {
    let said = sentences.unwrap_or("HW.0 a - OK. HW.1 b - OK. HW.2 stack: peak 1 of 4 bytes - OK.");
    J::Dict(vec![
        (
            "decision_summary".to_string(),
            J::s("The run held, HW.0 to HW.2 all of them."),
        ),
        (
            "verification".to_string(),
            J::s(format!("{said} Images {APP_HASH} {LAUNCH_HASH}. {extra}")),
        ),
    ])
}

fn entries(items: Vec<(&str, J)>) -> J {
    J::Dict(items.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

fn verification(text: String) -> J {
    J::Dict(vec![("verification".to_string(), J::s(text))])
}

fn whole() -> J {
    entries(vec![("Round 9", entry_of(None, ""))])
}

fn one(sentences: &str) -> J {
    entries(vec![("Round 9", entry_of(Some(sentences), ""))])
}

/// A later HARDWARE row on the same board, with its own record.
fn pool_table() -> J {
    let mut t = hardware_table();
    let row = j(&format!(
        r#"{{"board": "real/board", "link": "rmii-pool", "app": "adm",
            "network": "lwip-mac", "rust_target": "thumbv7em-none-eabihf",
            "grade": "HARDWARE", "requires": ["launch"],
            "witness": {{"record": "Round 12", "image_sha256": "{POOL_HASH}",
                "verdict": "HW.0 to HW.2 OK", "date": "2026-10-11", "by": "the lab session"}}}}"#
    ));
    if let J::List(rows) = at(&mut t, &["rows"]) {
        rows.push(row);
    }
    t
}

fn later_steps(steps: &str, hashes: &[&str]) -> J {
    entries(vec![
        ("Round 9", entry_of(None, "")),
        (
            "Round 12",
            verification(format!("{steps} Images {}.", hashes.join(" "))),
        ),
    ])
}

fn later(hashes: &[&str]) -> J {
    later_steps("HW.0 a - OK. HW.1 b - OK. HW.2 c - OK.", hashes)
}

/// A HARDWARE row narrowed to `steps`, its verdict text `verdict` (by default the steps, OK).
fn scoped(steps: &str, verdict: Option<&str>) -> J {
    let mut t = hardware_table();
    let row = at(&mut t, &["rows", "1"]);
    row.set("verdict_steps", J::s(steps));
    let verdict = verdict.map_or_else(|| format!("{steps} OK"), str::to_string);
    at(row, &["witness"]).set("verdict", J::s(verdict));
    t
}

fn two_runs() -> J {
    one("HW.0 a - OK. HW.1 b - OK. HW.2 c - OK. HW.3 d - OK.")
}

fn grammar_grows(files: &mut Files) {
    let path = "deploy/adm/HARDWARE_VERDICT.md";
    let text = files[path].clone();
    set(
        files,
        path,
        &format!("{text}HW.3 a link the first image does not carry\n"),
    );
}

fn build_values_overlays(files: &mut Files) {
    set(
        files,
        "deploy/adm/values.conf",
        &format!("# Values for a build.\n# {BUILD_ONLY_MARKER}\n\nCONFIG_X=y\n"),
    );
    set(files, "deploy/adm/lab_build_values.conf", "CONFIG_X=y\n");
    set(
        files,
        "deploy/adm/buried.conf",
        &format!("CONFIG_X=y\n# {BUILD_ONLY_MARKER}\n"),
    );
    set(
        files,
        "deploy/launch/values.conf",
        &format!("# {BUILD_ONLY_MARKER}\n"),
    );
}

/// One selftest case: a name, a table, the text a finding must hold (none: clean), a change to
/// the tree, and the store's entries.
struct Case {
    name: &'static str,
    table: J,
    needle: Option<&'static str>,
    mutate: Option<Mutate>,
    entries: Option<J>,
}

fn case(name: &'static str, table: J, needle: Option<&'static str>) -> Case {
    Case {
        name,
        table,
        needle,
        mutate: None,
        entries: None,
    }
}

impl Case {
    fn tree(mut self, mutate: Mutate) -> Case {
        self.mutate = Some(mutate);
        self
    }

    fn store(mut self, entries: J) -> Case {
        self.entries = Some(entries);
        self
    }

    /// The finding that the case did not get, or none when it held.
    fn failure(&self) -> Option<String> {
        let mut files = fixture_tree(self.entries.as_ref());
        if let Some(mutate) = self.mutate {
            mutate(&mut files);
        }
        let corpus = Corpus::in_memory(files);
        let got = match Tree::new(&corpus, Path::new("/fixture-root")).check(&self.table) {
            Ok(got) => got,
            Err(e) => return Some(format!("{}: the ledger was refused: {e}", self.name)),
        };
        match self.needle {
            None if got.is_empty() => None,
            None => Some(format!(
                "{}: expected clean, got {}",
                self.name,
                py_str_list(&got)
            )),
            Some(needle) if got.iter().any(|line| line.contains(needle)) => None,
            Some(needle) => Some(format!(
                "{}: expected a finding with {}, got {}",
                self.name,
                py_str(needle),
                py_str_list(&got)
            )),
        }
    }
}

/// A copy of the good table with one change.
fn good_with(change: impl FnOnce(&mut J)) -> J {
    let mut t = good_table();
    change(&mut t);
    t
}

fn hardware_with(change: impl FnOnce(&mut J)) -> J {
    let mut t = hardware_table();
    change(&mut t);
    t
}

fn sockets_row(overlays: &[&str]) -> J {
    good_with(|t| {
        let mut row = j(r#"{"board": "real/board", "link": "sockets", "app": "adm",
            "network": "zephyr-sockets", "rust_target": "thumbv7em-none-eabihf",
            "grade": "BUILT", "witness": {"lane": "Qzb"}, "requires": ["launch"]}"#);
        if !overlays.is_empty() {
            row.set("conf_overlay", J::strs(overlays.iter().copied()));
        }
        if let J::List(rows) = at(t, &["rows"]) {
            rows.push(row);
        }
    })
}

fn overlay_on(t: &mut J, path: &[&str], overlays: &[&str]) {
    at(t, path).set("conf_overlay", J::strs(overlays.iter().copied()));
}

fn cases() -> Vec<Case> {
    let lane = |l: &str| j(&format!(r#"{{"lane": "{l}"}}"#));
    vec![
        case("a consistent table is clean", good_table(), None),
        case(
            "an empty table",
            good_with(|t| t.set("rows", J::List(Vec::new()))),
            Some("no rows"),
        ),
        case(
            "a reordered grade list",
            good_with(|t| t.set("grades", J::strs(["BUILT"]))),
            Some("grades must be exactly"),
        ),
        case(
            "an unknown grade",
            good_with(|t| at(t, &["rows", "0"]).set("grade", J::s("SUPPORTED"))),
            Some("unknown grade"),
        ),
        case(
            "a duplicate triple",
            good_with(|t| append_copy(t, "rows", 0)),
            Some("not unique"),
        ),
        case(
            "a witness on DECLARED",
            good_with(|t| at(t, &["rows", "2"]).set("witness", lane("Qz"))),
            Some("DECLARED carries a witness"),
        ),
        case(
            "BUILT without a rust target",
            good_with(|t| pop(at(t, &["rows", "1"]), "rust_target")),
            Some("needs rust_target"),
        ),
        case(
            "a QEMU lane nobody registers",
            good_with(|t| at(t, &["rows", "0", "witness"]).set("lane", J::s("Qghost"))),
            Some("not registered"),
        ),
        case(
            "a QEMU lane that boots another machine",
            good_with(|t| at(t, &["rows", "0", "witness"]).set("qemu_machine", J::s("virt"))),
            Some("never starts QEMU"),
        ),
        case(
            "a QEMU lane whose leg's helper boots the machine is clean",
            good_table(),
            None,
        )
        .tree(|files| set(files, RUN_CI, FIX_RUN_CI_HELPER)),
        case(
            "a QEMU lane whose leg's helper boots another machine",
            good_with(|t| at(t, &["rows", "0", "witness"]).set("qemu_machine", J::s("virt"))),
            Some("never starts QEMU"),
        )
        .tree(|files| set(files, RUN_CI, FIX_RUN_CI_HELPER)),
        case(
            "a helper that boots the machine and that the lane never calls",
            good_table(),
            Some("never starts QEMU"),
        )
        .tree(|files| set(files, RUN_CI, FIX_RUN_CI_UNCALLED)),
        // Red if a lane's text ends at the first `}` in column 0: the boot after it is never read.
        case(
            "a QEMU lane with a } in a heredoc before its boot is clean",
            good_table(),
            None,
        )
        .tree(|files| set(files, RUN_CI, FIX_RUN_CI_HEREDOC)),
        case(
            "a QEMU lane with a } in a string before its boot is clean",
            good_table(),
            None,
        )
        .tree(|files| set(files, RUN_CI, FIX_RUN_CI_STRING)),
        // Red if a comment of the lane is read as code.
        case(
            "a QEMU lane that names its machine only in a comment",
            good_table(),
            Some("never starts QEMU"),
        )
        .tree(|files| set(files, RUN_CI, FIX_RUN_CI_COMMENT)),
        case(
            "a dispatch script whose functions cannot be told apart",
            good_table(),
            Some("cannot be read in scripts/run-ci.sh: line 13: a ' is not closed"),
        )
        .tree(|files| {
            set(
                files,
                RUN_CI,
                &format!("{FIX_RUN_CI_HELPER}broken() {{\n    echo 'open\n}}\n"),
            )
        }),
        case(
            "an unknown network",
            good_with(|t| at(t, &["rows", "1"]).set("network", J::s("carrier-pigeon"))),
            Some("is not one of"),
        ),
        case(
            "a backend choice in a file the Kconfig rsources is the app's",
            good_table(),
            None,
        )
        .tree(|files| {
            set(files, "deploy/adm/Kconfig.axes", FIX_KCONFIG);
            set(files, "deploy/adm/Kconfig", "rsource \"Kconfig.axes\"\n");
        }),
        case(
            "an app whose Kconfig tree has no backend choice",
            good_table(),
            Some("defines no network backend"),
        )
        .tree(|files| {
            set(
                files,
                "deploy/adm/Kconfig.axes",
                "config WZ_OTHER\n\tbool\n",
            );
            set(files, "deploy/adm/Kconfig", "rsource \"Kconfig.axes\"\n");
        }),
        case(
            "Qzb in no hosted job",
            good_table(),
            Some("runs --layer Qzb"),
        )
        .tree(|files| {
            set(files, CI_YML, "run: bash scripts/run-ci.sh --layer Qz\n");
        }),
        case(
            "a conf_overlay that is not a file",
            good_table(),
            Some("conf_overlay"),
        )
        .tree(|files| {
            files.remove("deploy/adm/extra.conf");
        }),
        case(
            "a dtc_overlay that is not a file",
            good_table(),
            Some("dtc_overlay"),
        )
        .tree(|files| {
            files.remove("deploy/adm/x.overlay");
        }),
        case(
            "an overlay that switches the board to the sockets backend is clean",
            sockets_row(&["sock.conf"]),
            None,
        ),
        case(
            "the same row without that overlay is a finding",
            sockets_row(&[]),
            Some("selects"),
        ),
        case("a conf with no row", good_table(), Some("no row of")).tree(|files| {
            set(files, "deploy/adm/boards/stray_board.conf", "CONFIG_X=y\n");
        }),
        case(
            "fixture entropy on a BUILT board",
            good_table(),
            Some("predictable cookie"),
        )
        .tree(|files| {
            set(
                files,
                "deploy/adm/boards/real_board.conf",
                "CONFIG_TEST_RANDOM_GENERATOR=y\nCONFIG_WZ_NET_BACKEND_LWIP_MAC=y\n",
            );
        }),
        case(
            "a conf selecting another backend",
            good_table(),
            Some("selects"),
        )
        .tree(|files| {
            set(
                files,
                "deploy/adm/boards/real_board.conf",
                "CONFIG_WZ_NET_BACKEND_ZEPHYR_SOCKETS=y\n",
            );
        }),
        case(
            "lwip-mac without its backend selected",
            good_table(),
            Some("does not select"),
        )
        .tree(|files| {
            set(files, "deploy/adm/boards/real_board.conf", "CONFIG_X=y\n");
        }),
        case(
            "a companion whose app is absent",
            good_table(),
            Some("does not exist"),
        )
        .tree(|files| {
            files.remove("deploy/launch/CMakeLists.txt");
        }),
        case(
            "a companion that starts no graded image",
            good_with(|t| at(t, &["companions", "0"]).set("starts", J::s("nowhere/board"))),
            Some("which no row"),
        ),
        case(
            "a BUILT companion witnessed by another lane",
            good_with(|t| at(t, &["companions", "0"]).set("witness", lane("Qz"))),
            Some("witness lane must be"),
        ),
        case(
            "a companion graded outside the scale",
            good_with(|t| at(t, &["companions", "0"]).set("grade", J::s("SUPPORTED"))),
            Some("is not one of"),
        ),
        case(
            "companions that are not a list",
            good_with(|t| t.set("companions", J::Dict(Vec::new()))),
            Some("must be a list"),
        ),
        case(
            "a row that requires an unlisted companion",
            good_with(|t| t.set("companions", J::List(Vec::new()))),
            Some("which no companion"),
        ),
        case(
            "a row above its companion's grade",
            good_with(|t| {
                let comp = at(t, &["companions", "0"]);
                comp.set("grade", J::s("DECLARED"));
                pop(comp, "witness");
            }),
            Some("lowest grade of what it runs with"),
        ),
        case(
            "requires that is not a list",
            good_with(|t| at(t, &["rows", "1"]).set("requires", J::s("launch"))),
            Some("requires must be a list"),
        ),
        case(
            "a witness on a DECLARED companion",
            good_with(|t| {
                let comp = at(t, &["companions", "0"]);
                comp.set("witness", lane("Qzb"));
                comp.set("grade", J::s("DECLARED"));
            }),
            Some("carries a witness"),
        ),
        case(
            "a duplicate companion",
            good_with(|t| append_copy(t, "companions", 0)),
            Some("not unique"),
        ),
        // HARDWARE: the first run of a pair, and the records that are not whole.
        case(
            "a HARDWARE row with its companion and a whole record",
            hardware_table(),
            None,
        )
        .store(whole()),
        case(
            "HARDWARE whose entry is absent",
            hardware_table(),
            Some("not a changelog entry"),
        ),
        case(
            "a companion whose record is another entry than the row's",
            hardware_with(|t| {
                at(t, &["companions", "0", "witness"]).set("record", J::s("Round 8"));
            }),
            None,
        )
        .store(entries(vec![
            ("Round 9", entry_of(None, "")),
            ("Round 8", entry_of(None, "")),
        ])),
        case(
            "a first row whose record does not name the launcher it ran with",
            hardware_with(|t| {
                at(t, &["companions", "0", "witness"]).set("record", J::s("Round 8"));
            }),
            Some("never names the image hash of 'launch'"),
        )
        .store(entries(vec![
            (
                "Round 9",
                verification(format!(
                    "HW.0 a - OK. HW.1 b - OK. HW.2 c - OK. Image {APP_HASH}."
                )),
            ),
            ("Round 8", entry_of(None, "")),
        ])),
        case(
            "a later row whose own record names the launcher it ran with",
            pool_table(),
            None,
        )
        .store(later(&[POOL_HASH, LAUNCH_HASH])),
        case(
            "a later record naming another launcher image",
            pool_table(),
            Some("besides the row's own"),
        )
        .store(later(&[POOL_HASH, OTHER_LAUNCH])),
        case(
            "a later record naming no launcher image",
            pool_table(),
            Some("never names the image hash of 'launch'"),
        )
        .store(later(&[POOL_HASH])),
        case(
            "a launcher hash only inside a longer hex run",
            pool_table(),
            Some("never names the image hash of 'launch'"),
        )
        .store(later(&[POOL_HASH, &format!("{LAUNCH_HASH}{OTHER_LAUNCH}")])),
        case(
            "a later record that names the launcher and not the row's image",
            pool_table(),
            Some("does not appear"),
        )
        .store(later(&[LAUNCH_HASH])),
        case(
            "a later record whose step failed",
            pool_table(),
            Some("does not say HW.1 held"),
        )
        .store(later_steps(
            "HW.0 a - OK. HW.1 b FAIL. HW.2 c - OK.",
            &[POOL_HASH, LAUNCH_HASH],
        )),
        case(
            "a later record that only cites the first round's pair",
            pool_table(),
            Some("does not appear"),
        )
        .store(entries(vec![
            ("Round 9", entry_of(None, "")),
            ("Round 12", entry_of(None, "")),
        ])),
        case(
            "a row whose image hash is its companion's",
            {
                let mut t = pool_table();
                at(&mut t, &["rows", "3", "witness"]).set("image_sha256", J::s(LAUNCH_HASH));
                t
            },
            Some("both halves"),
        )
        .store(later(&[LAUNCH_HASH])),
        case(
            "a companion hash the record never mentions",
            hardware_with(|t| {
                at(t, &["companions", "0", "witness"]).set("image_sha256", J::s(OTHER_LAUNCH));
            }),
            Some("does not appear"),
        )
        .store(whole()),
        case(
            "a hash that is not a sha256",
            hardware_with(|t| at(t, &["rows", "1", "witness"]).set("image_sha256", J::s("ab"))),
            Some("64 lowercase hex"),
        )
        .store(whole()),
        case(
            "a date that is not a date",
            hardware_with(|t| at(t, &["rows", "1", "witness"]).set("date", J::s("yesterday"))),
            Some("YYYY-MM-DD"),
        )
        .store(whole()),
        case(
            "a record missing a step",
            hardware_table(),
            Some("never names step HW.2"),
        )
        .store(one("HW.0 a - OK. HW.1 b - OK.")),
        case(
            "a step the record only mentions",
            hardware_table(),
            Some("never names step HW.1"),
        )
        .store(entries(vec![(
            "Round 9",
            entry_of(
                Some("HW.0 a - OK. HW.2 c - OK. HW.1 was skipped."),
                "Another line - OK.",
            ),
        )])),
        case(
            "a step that failed",
            hardware_table(),
            Some("does not say HW.1 held"),
        )
        .store(one("HW.0 a - OK. HW.1 b FAIL. HW.2 c - OK.")),
        case(
            "a step that failed and was later said OK",
            hardware_table(),
            Some("does not say HW.1 held"),
        )
        .store(one("HW.0 a - OK. HW.1 b FAIL. HW.1 b - OK. HW.2 c - OK.")),
        case(
            "a word FAIL in another paragraph fails no step",
            hardware_table(),
            None,
        )
        .store(entries(vec![(
            "Round 9",
            entry_of(None, "The check prints a FAIL line when it does not hold."),
        )])),
        case(
            "a HARDWARE row with a partial record",
            hardware_with(|t| {
                at(t, &["rows", "1"]).set("witness", j(r#"{"record": "Round 9"}"#));
            }),
            Some("lacks"),
        )
        .store(whole()),
        case(
            "a HARDWARE companion with a partial record",
            hardware_with(|t| {
                at(t, &["companions", "0"]).set("witness", j(r#"{"record": "Round 9"}"#));
            }),
            Some("lacks"),
        )
        .store(whole()),
        case(
            "HARDWARE for an app with no grammar",
            hardware_table(),
            Some("no verdict grammar"),
        )
        .tree(|files| {
            files.remove("deploy/adm/HARDWARE_VERDICT.md");
        })
        .store(whole()),
        case(
            "a grammar that names no step",
            hardware_table(),
            Some("names no step"),
        )
        .tree(|files| {
            set(
                files,
                "deploy/adm/HARDWARE_VERDICT.md",
                "nothing to grade\n",
            )
        })
        .store(whole()),
        // The verdict scope: a row names the steps its record was made against.
        case(
            "a grammar that grew a step under a row with no scope",
            hardware_table(),
            Some("never names step HW.3"),
        )
        .tree(grammar_grows)
        .store(whole()),
        case(
            "a row scoped to the steps its record was made against",
            scoped("HW.0 to HW.2", None),
            None,
        )
        .tree(grammar_grows)
        .store(whole()),
        case("a single-step scope", scoped("HW.1", None), None)
            .tree(grammar_grows)
            .store(whole()),
        case(
            "a scoped row whose record lacks a step inside the scope",
            scoped("HW.0 to HW.2", None),
            Some("never names step HW.2"),
        )
        .tree(grammar_grows)
        .store(one("HW.0 a - OK. HW.1 b - OK.")),
        case(
            "a scoped row whose record says a step inside the scope failed",
            scoped("HW.0 to HW.2", None),
            Some("does not say HW.1 held"),
        )
        .tree(grammar_grows)
        .store(one("HW.0 a - OK. HW.1 b FAIL. HW.2 c - OK.")),
        case(
            "a scope naming a step the grammar does not publish",
            scoped("HW.0 to HW.4", None),
            Some("which HARDWARE_VERDICT.md does not publish"),
        )
        .tree(grammar_grows)
        .store(whole()),
        case(
            "a scope that is not a step expression",
            scoped("steps 0 to 2", Some("HW.0 to HW.2 OK")),
            Some("is not of the form"),
        )
        .tree(grammar_grows)
        .store(whole()),
        case(
            "a scope of two ranges, each step of both named OK",
            scoped("HW.0 to HW.1 and HW.3", None),
            None,
        )
        .tree(grammar_grows)
        .store(two_runs()),
        case(
            "a scope of two ranges whose record lacks a step of the second",
            scoped("HW.0 to HW.1 and HW.3", None),
            Some("never names step HW.3"),
        )
        .tree(grammar_grows)
        .store(one("HW.0 a - OK. HW.1 b - OK. HW.2 c - OK.")),
        case(
            "a scope of two ranges whose record says a step of the second failed",
            scoped("HW.0 to HW.1 and HW.3", None),
            Some("does not say HW.3 held"),
        )
        .tree(grammar_grows)
        .store(one("HW.0 a - OK. HW.1 b - OK. HW.3 d FAIL.")),
        case(
            "a scope whose second range is one the grammar does not publish",
            scoped("HW.0 to HW.1 and HW.3 to HW.4", None),
            Some("which HARDWARE_VERDICT.md does not publish"),
        )
        .tree(grammar_grows)
        .store(two_runs()),
        case(
            "a scope of two ranges the verdict text spells in the same words",
            scoped("HW.0 and HW.2 to HW.3", None),
            None,
        )
        .tree(grammar_grows)
        .store(two_runs()),
        case(
            "a scope of two ranges the verdict text opens with only the first of",
            scoped("HW.0 to HW.1 and HW.3", Some("HW.0 to HW.1 OK")),
            Some("opens with"),
        )
        .tree(grammar_grows)
        .store(two_runs()),
        case(
            "a scope whose ranges are out of order",
            scoped("HW.2 and HW.0 to HW.1", None),
            Some("ascending order"),
        )
        .tree(grammar_grows)
        .store(two_runs()),
        case(
            "a scope whose ranges overlap",
            scoped("HW.0 to HW.2 and HW.2 to HW.3", None),
            Some("ascending order"),
        )
        .tree(grammar_grows)
        .store(two_runs()),
        case(
            "a scope that ends in a joiner",
            scoped("HW.0 to HW.2 and", None),
            Some("is not of the form"),
        )
        .tree(grammar_grows)
        .store(whole()),
        case(
            "a scope that ends before it starts",
            scoped("HW.2 to HW.0", None),
            Some("ends before it starts"),
        )
        .tree(grammar_grows)
        .store(whole()),
        case(
            "a scope the record's verdict text does not open with",
            scoped("HW.0 to HW.1", Some("HW.0 to HW.2 OK")),
            Some("opens with"),
        )
        .tree(grammar_grows)
        .store(whole()),
        case(
            "a scope that is only a prefix of the verdict text's",
            scoped("HW.0", Some("HW.0 to HW.2 OK")),
            Some("opens with"),
        )
        .tree(grammar_grows)
        .store(whole()),
        case(
            "a HARDWARE row above its BUILT companion",
            hardware_with(|t| {
                let comp = at(t, &["companions", "0"]);
                comp.set("grade", J::s("BUILT"));
                comp.set("witness", j(r#"{"lane": "Qzb"}"#));
            }),
            Some("lowest grade of what it runs with"),
        )
        .store(whole()),
        case(
            "a BUILT row over a HARDWARE companion",
            hardware_with(|t| {
                let row = at(t, &["rows", "1"]);
                row.set("grade", J::s("BUILT"));
                row.set("witness", j(r#"{"lane": "Qzb"}"#));
            }),
            None,
        )
        .store(whole()),
        // Build-only overlays: a BUILT row may list one; what claims hardware may not.
        case(
            "a BUILT row may list a build-only overlay",
            good_with(|t| overlay_on(t, &["rows", "1"], &["values.conf"])),
            None,
        )
        .tree(build_values_overlays),
        case(
            "a HARDWARE row listing a build-only overlay",
            hardware_with(|t| overlay_on(t, &["rows", "1"], &["values.conf"])),
            Some("made-up build values"),
        )
        .tree(build_values_overlays)
        .store(whole()),
        case(
            "a build-only overlay among others on a HARDWARE row",
            hardware_with(|t| overlay_on(t, &["rows", "1"], &["extra.conf", "values.conf"])),
            Some("'values.conf'"),
        )
        .tree(build_values_overlays)
        .store(whole()),
        case(
            "a build-only overlay known by its name alone",
            hardware_with(|t| overlay_on(t, &["rows", "1"], &["lab_build_values.conf"])),
            Some("made-up build values"),
        )
        .tree(build_values_overlays)
        .store(whole()),
        case(
            "a marker below the settings is not the file's statement",
            hardware_with(|t| overlay_on(t, &["rows", "1"], &["buried.conf"])),
            None,
        )
        .tree(build_values_overlays)
        .store(whole()),
        case(
            "a row that cites a record is a hardware claim",
            good_with(|t| {
                overlay_on(t, &["rows", "1"], &["values.conf"]);
                at(t, &["rows", "1"]).set("witness", j(r#"{"lane": "Qzb", "record": "Round 9"}"#));
            }),
            Some("made-up build values"),
        )
        .tree(build_values_overlays)
        .store(whole()),
        case(
            "a HARDWARE companion listing a build-only overlay",
            hardware_with(|t| overlay_on(t, &["companions", "0"], &["values.conf"])),
            Some("made-up build values"),
        )
        .tree(build_values_overlays)
        .store(whole()),
    ]
}

fn selftest() -> Report {
    let mut report = Report::default();
    let failures: Vec<String> = cases().iter().filter_map(Case::failure).collect();
    if failures.is_empty() {
        report.out("zephyr-board-table: selftest ok (every refusal arm fires on its fixture)");
        return report;
    }
    report.out("zephyr-board-table: SELFTEST FAIL");
    for line in failures {
        report.out(format!("  {line}"));
    }
    report.code = 1;
    report
}

/// The gate.
pub struct ZephyrBoardTable;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &ZephyrBoardTable;

impl Gate for ZephyrBoardTable {
    fn origin(&self) -> Origin {
        Origin::Script("scripts/lib/zephyr_board_table_gate.py")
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

    /// The rows the Zephyr build lane builds.
    #[cfg(test)]
    fn lane_forms(&self) -> &'static [&'static [&'static str]] {
        &[&["--build-rows"]]
    }

    /// The script checks the table when it is given no argument.
    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    fn check(&self, cx: &Context) -> Report {
        self.main(cx, &[])
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    /// The script reads its argv by hand: `--selftest`, `--build-rows`, or nothing.
    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        if argv == ["--selftest"] {
            return selftest();
        }
        match cx.corpus() {
            Ok(corpus) => run(corpus, cx.root(), argv),
            Err(e) => Report::refused(format!("zephyr-board-table: {e}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "zephyr_board_table_gate");
    }

    fn args(argv: &[&str]) -> Vec<String> {
        argv.iter().map(|a| a.to_string()).collect()
    }

    /// The fixture tree with `table` as the board table.
    fn tree_with(table: &J) -> Corpus {
        let mut files = fixture_tree(None);
        set(&mut files, TABLE, &py::dumps(table, Dump::DEFAULT));
        Corpus::in_memory(files)
    }

    #[test]
    fn zephyr_board_table_gate_selftest_fires_every_arm() {
        let report = selftest();
        assert_eq!(
            report.stdout,
            "zephyr-board-table: selftest ok (every refusal arm fires on its fixture)\n"
        );
        assert_eq!(report.code, 0);
        assert_eq!(cases().len(), 90);
    }

    #[test]
    fn zephyr_board_table_gate_says_ok_with_the_rows_by_grade() {
        let report = run(&tree_with(&good_table()), Path::new("/r"), &[]);
        assert_eq!(report.code, 0, "{}", report.stdout);
        assert_eq!(
            report.stdout,
            "zephyr-board-table: OK -- 3 row(s): 1 DECLARED, 1 BUILT, 1 QEMU, 0 HARDWARE\n"
        );
    }

    #[test]
    fn zephyr_board_table_gate_prints_the_rows_layer_qzb_builds() {
        let report = run(
            &tree_with(&good_table()),
            Path::new("/r"),
            &args(&["--build-rows"]),
        );
        assert_eq!(report.code, 0, "{}", report.stderr);
        assert_eq!(
            report.stdout,
            concat!(
                "real/board\tadm\tthumbv7em-none-eabihf\trmii\t-\textra.conf\tx.overlay\n",
                "real/board-m0p\tlaunch\t-\tcompanion\treal/board\t-\t\n",
            )
        );
    }

    #[test]
    fn zephyr_board_table_gate_lists_its_findings_and_refuses_the_build_rows() {
        let empty = good_with(|t| t.set("rows", J::List(Vec::new())));
        let report = run(&tree_with(&empty), Path::new("/r"), &[]);
        assert_eq!(report.code, 1);
        assert_eq!(
            report.stdout,
            concat!(
                "zephyr-board-table: FAIL -- 1 finding(s)\n",
                "  deploy/zephyr-boards.json: no rows -- a table with no population grades ",
                "nothing\n",
            )
        );
        let rows = run(
            &tree_with(&empty),
            Path::new("/r"),
            &args(&["--build-rows"]),
        );
        assert_eq!(rows.code, 1);
        assert!(rows.stdout.is_empty());
        assert!(rows
            .stderr
            .starts_with("zephyr-board-table: deploy/zephyr-boards.json: no rows"));
    }

    #[test]
    fn zephyr_board_table_gate_refuses_an_argument_and_an_absent_table() {
        let report = run(&tree_with(&good_table()), Path::new("/r"), &args(&["--x"]));
        assert_eq!(report.code, 2);
        assert_eq!(
            report.stdout,
            "zephyr-board-table: unknown argument '--x'; use --selftest or --build-rows\n"
        );
        let absent = run(
            &Corpus::in_memory(fixture_tree(None)),
            Path::new("/r"),
            &args(&["--build-rows"]),
        );
        assert_eq!(absent.code, 2);
        assert_eq!(
            absent.stdout,
            concat!(
                "zephyr-board-table: cannot read deploy/zephyr-boards.json: [Errno 2] No such ",
                "file or directory: '/r/deploy/zephyr-boards.json'\n",
            )
        );
    }

    #[test]
    fn zephyr_board_table_gate_reads_a_step_verdict_by_its_sentence() {
        let held = step_verdicts("HW.0 a - OK. HW.1 b FAIL. HW.1 b - OK. HW.2 runs. Then - OK.");
        assert_eq!(held.get("0"), Some(&true));
        assert_eq!(held.get("1"), Some(&false));
        assert_eq!(held.get("2"), None);
        let json = step_verdicts(r#"{"a": "HW.3 c - OK", "b": "HW.4 d\n - OK"}"#);
        assert_eq!(json.get("3"), Some(&true));
        assert_eq!(json.get("4"), None);
    }

    #[test]
    fn zephyr_board_table_gate_reads_a_scope_of_steps() {
        let published: Vec<String> = ["0", "1", "2", "3"].map(String::from).to_vec();
        let witness = j(r#"{"verdict": "HW.0 to HW.1 and HW.3 OK"}"#);
        let row = j(r#"{"verdict_steps": "HW.0 to HW.1 and HW.3"}"#);
        let (wanted, findings) = scoped_steps("row", &row, &published, &witness);
        assert_eq!(wanted, ["0", "1", "3"]);
        assert!(findings.is_empty(), "{findings:?}");
        let (wanted, _) = scoped_steps("row", &j("{}"), &published, &witness);
        assert_eq!(wanted, published);
        let bad = j(r#"{"verdict_steps": 7}"#);
        let (_, findings) = scoped_steps("row", &bad, &published, &witness);
        assert_eq!(
            findings,
            [
                "row: verdict_steps 7 is not of the form 'HW.<a> to HW.<b>' or 'HW.<a>', alone or \
              several joined by ' and '"
            ]
        );
    }

    #[test]
    fn zephyr_board_table_gate_sorts_the_grammar_steps_by_number() {
        let mut steps: Vec<String> = ["10", "9", "2", "0"].map(String::from).to_vec();
        steps.sort_by(|a, b| by_number(a, b));
        assert_eq!(steps, ["0", "2", "9", "10"]);
    }
}
