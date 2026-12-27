// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `store-reader-lane`: every script that reads the atomic store runs in a lane whose hosted job
//! provisions `mnemosyne-cli` and arms the lane's `WZ_*_REQUIRE`.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! store_reader_lane_lint`. It is the port of the script of the same name, whose output it gave
//! byte for byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! A gate that reads the atomic store runs on a hosted job that installs `mnemosyne-cli`. Store
//! readers are found by content (a script that names `mnemosyne-cli`, the sidecar path or the
//! shared `inventory_kinds` predicate); the lane that runs each is resolved through
//! `scripts/run-ci.sh`, and that lane must appear in `.github/workflows/ci.yml` in a job that runs
//! `install-mnemosyne-cli.sh`, with its step setting a `WZ_*_REQUIRE`, so that a missing tool fails
//! rather than skips.
//!
//! The script reads no argument: whatever its argv, it runs the check, and it has no
//! `--selftest`. So this gate's `main` runs the check for any argv, and its `selftest` is the
//! check too; the rules are driven over fixtures by the cargo tests below.
//!
//! # Differences from the script
//!
//! 1. The scripts (`scripts/*.sh`, `scripts/*.py`, `scripts/lib/*.sh`, `scripts/lib/*.py`; the
//!    tables and lists beside them there are data, which reads nothing) and the hooks
//!    (`.githooks/*`) are the corpus's: tracked, and untracked but not ignored. The script globs
//!    the disk, so it also reads an ignored file there. A file that is not UTF-8 is read with its
//!    invalid bytes replaced.
//! 2. The tree is the one the gate is handed, where the script reads the working directory.
//! 3. A corpus that cannot be read ends with `store-reader lane gate FAIL: <why>` on stderr,
//!    exit 1, where the script ends with a traceback.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::LazyLock;

use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

use crate::gate::{Context, Gate, Origin, Reads, Report, HOSTED_WORKFLOWS};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &[],
};

/// What makes a script a store reader.
const STORE_MARKERS: [&str; 3] = ["mnemosyne-cli", "workspace.atomic.json", "inventory_kinds"];
/// `mnemosyne-cli` inside these is the installer naming what it installs.
const NOT_A_READ: [&str; 2] = ["install-mnemosyne-cli", "verify-mnemosyne"];
/// The drivers, which name every gate by construction.
const DRIVERS: [&str; 2] = ["run-ci.sh", "round-runner.sh"];
const INSTALLER_PREFIXES: [&str; 2] = ["install-mnemosyne", "verify-mnemosyne"];

static INVOCATION: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"(?m)^(?!\s*#).*\b(?:bash|sh|python3|source|\.)(?:\s+-[A-Za-z]+)*\s+\S*?([A-Za-z0-9_.-]+\.(?:sh|py))\b",
        pyre::NONE,
    )
});
static RUN_LAYER: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"(?m)^run_layer ([A-Za-z0-9]+) ([a-zA-Z0-9_]+)", pyre::NONE));
static SHELL_FN_OPEN: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^([a-zA-Z0-9_]+)\(\)\s*\{", pyre::NONE));
static REQUIRE_ENV: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"(?m)^\s*(WZ_[A-Z0-9]+_REQUIRE):\s", pyre::NONE));
static CI_JOB: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"(?m)^  (?=[a-zA-Z0-9_-]+:\s*$)", pyre::NONE));
static RUNS_INSTALLER: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"(?m)^\s*run:.*install-mnemosyne-cli\.sh", pyre::NONE));
static STEP: LazyLock<Re> = LazyLock::new(|| Re::new(r"(?m)^      - name:", pyre::NONE));

const RUNCI: &str = "scripts/run-ci.sh";

/// Python's `re.split` over a pattern with no group: the pieces between its matches.
fn split<'t>(pattern: &Re, text: &'t str) -> Vec<&'t str> {
    let mut pieces = Vec::new();
    let mut at = 0;
    for m in pattern.finditer(text) {
        pieces.push(&text[at..m.start()]);
        at = m.end();
    }
    pieces.push(&text[at..]);
    pieces
}

/// The scripts by file name, a later glob's file replacing an earlier one's of the same name.
fn scripts_by_name(corpus: &Corpus) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let globbed = |dir: &str, suffix: Option<&str>| -> Vec<(String, String)> {
        let mut found: Vec<(String, String)> = corpus
            .entries_in(&[format!("{dir}*")])
            .filter(|(_, entry)| entry.is_blob())
            .filter_map(|(path, _)| {
                let name = path.strip_prefix(dir)?;
                let ok = !name.contains('/')
                    && !name.is_empty()
                    && !name.starts_with('.')
                    && suffix.is_none_or(|s| name.ends_with(s));
                ok.then(|| (name.to_string(), path.clone()))
            })
            .collect();
        found.sort_by(|a, b| a.1.cmp(&b.1));
        found
    };
    for (dir, suffix) in [
        ("scripts/", Some(".sh")),
        ("scripts/", Some(".py")),
        ("scripts/lib/", Some(".sh")),
        ("scripts/lib/", Some(".py")),
    ] {
        for (name, path) in globbed(dir, suffix) {
            out.insert(name, path);
        }
    }
    out
}

fn shell_functions(text: &str) -> HashMap<String, String> {
    let mut fns = HashMap::new();
    let mut name: Option<String> = None;
    let mut body: Vec<&str> = Vec::new();
    for line in py::splitlines(text) {
        if let Some(opened) = SHELL_FN_OPEN.match_(line) {
            name = Some(opened.g(1).to_string());
            body.clear();
            continue;
        }
        let Some(current) = &name else {
            continue;
        };
        if line.starts_with('}') {
            fns.insert(current.clone(), body.join("\n"));
            name = None;
        } else {
            body.push(line);
        }
    }
    fns
}

/// The file with its module docstring and comment lines removed.
fn code_only(text: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    let mut fence: Option<&str> = None;
    for line in py::splitlines(text) {
        let stripped = py::strip(line);
        match fence {
            None => {
                if stripped.starts_with("\"\"\"") || stripped.starts_with("'''") {
                    let quote = &stripped[..3];
                    let rest = &stripped[3..];
                    if rest.ends_with(quote) && rest.len() >= 3 {
                        continue;
                    }
                    fence = Some(quote);
                    continue;
                }
                if stripped.starts_with('#') {
                    continue;
                }
                out.push(line);
            }
            Some(quote) => {
                if stripped.ends_with(quote) {
                    fence = None;
                }
            }
        }
    }
    out.join("\n")
}

fn reads_the_store(text: &str) -> bool {
    let body = code_only(text);
    STORE_MARKERS.iter().any(|marker| {
        if *marker == "mnemosyne-cli" {
            needs_the_reader(text)
        } else {
            body.contains(marker)
        }
    })
}

/// Whether the script reads the store through `mnemosyne-cli`.
fn needs_the_reader(text: &str) -> bool {
    code_only(text)
        .lines()
        .any(|line| line.contains("mnemosyne-cli") && !NOT_A_READ.iter().any(|c| line.contains(c)))
}

/// What a script's text runs, of the known scripts.
fn invoked(text: &str, known: &BTreeMap<String, String>) -> BTreeSet<String> {
    INVOCATION
        .findall(text)
        .into_iter()
        .filter(|n| known.contains_key(n))
        .collect()
}

struct Tree<'c> {
    corpus: &'c Corpus,
    known: BTreeMap<String, String>,
    edges: std::cell::RefCell<HashMap<String, BTreeSet<String>>>,
}

impl<'c> Tree<'c> {
    fn text(&self, name: &str) -> Result<&'c str, String> {
        let path = &self.known[name];
        match self.corpus.text(path) {
            Ok(text) => Ok(text.unwrap_or("")),
            Err(e) => Err(e.to_string()),
        }
    }

    /// What the known script `name` runs, read once.
    fn invoked_by(&self, name: &str) -> Result<BTreeSet<String>, String> {
        if let Some(found) = self.edges.borrow().get(name) {
            return Ok(found.clone());
        }
        let found = invoked(self.text(name)?, &self.known);
        self.edges
            .borrow_mut()
            .insert(name.to_string(), found.clone());
        Ok(found)
    }

    /// Every script `text` runs, transitively, through invocation edges.
    fn reachable(&self, text: &str) -> Result<BTreeSet<String>, String> {
        let mut seen = BTreeSet::new();
        let mut frontier = invoked(text, &self.known);
        while let Some(name) = frontier.pop_first() {
            if seen.contains(&name) || DRIVERS.contains(&name.as_str()) {
                continue;
            }
            frontier.extend(self.invoked_by(&name)?);
            seen.insert(name);
        }
        Ok(seen)
    }
}

fn file_text<'c>(corpus: &'c Corpus, path: &str) -> Result<Option<&'c str>, String> {
    corpus.text(path).map_err(|e| e.to_string())
}

fn check(corpus: &Corpus) -> Result<Report, String> {
    let mut report = Report::default();
    let fail = |line: String| -> Result<Report, String> { Ok(Report::refused(line)) };
    let Some(run_text) = file_text(corpus, RUNCI)? else {
        return fail(format!(
            "store-reader lane gate FAIL: {RUNCI} not found (wrong cwd?)"
        ));
    };
    let mut workflows: Vec<(&str, &str)> = Vec::new();
    for path in HOSTED_WORKFLOWS {
        let Some(text) = file_text(corpus, path)? else {
            return fail(format!(
                "store-reader lane gate FAIL: {path} not found (wrong cwd?)"
            ));
        };
        workflows.push((path.rsplit('/').next().unwrap_or(path), text));
    }
    let tree = Tree {
        corpus,
        known: scripts_by_name(corpus),
        edges: Default::default(),
    };
    let fns = shell_functions(run_text);
    let mut lanes: BTreeMap<String, String> = BTreeMap::new();
    for m in RUN_LAYER.finditer(run_text) {
        if fns.contains_key(m.g(2)) {
            lanes.insert(m.g(1).to_string(), m.g(2).to_string());
        }
    }
    if lanes.is_empty() {
        return fail(
            "store-reader lane gate FAIL: no `run_layer` lines resolved to a function; the \
             run-ci.sh patterns have drifted and this check asserted nothing"
                .to_string(),
        );
    }
    let mut readers = Vec::new();
    for name in tree.known.keys() {
        if DRIVERS.contains(&name.as_str())
            || INSTALLER_PREFIXES.iter().any(|p| name.starts_with(p))
        {
            continue;
        }
        if reads_the_store(tree.text(name)?) {
            readers.push(name.clone());
        }
    }
    if readers.is_empty() {
        return fail(
            "store-reader lane gate FAIL: no store-reading script matched. Either the markers \
             have drifted or the population is empty, and both are broken rather than clean."
                .to_string(),
        );
    }
    let mut lane_reach: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    for (lane, function) in &lanes {
        lane_reach.insert(lane, tree.reachable(&fns[function])?);
    }
    // The jobs, `<workflow>:<job>`, in the workflows' order; a later job of one name replaces an
    // earlier one's block.
    let mut jobs: Vec<(String, &str)> = Vec::new();
    for (base, text) in &workflows {
        for block in split(&CI_JOB, text).into_iter().skip(1) {
            let name = format!("{base}:{}", block.split(':').next().unwrap_or(block));
            match jobs.iter_mut().find(|(n, _)| *n == name) {
                Some(job) => job.1 = block,
                None => jobs.push((name, block)),
            }
        }
    }
    let provisioning: Vec<(String, &str)> = jobs
        .into_iter()
        .filter(|(_, block)| RUNS_INSTALLER.is_match(block))
        .collect();
    if provisioning.is_empty() {
        return fail(
            "store-reader lane gate FAIL: no hosted workflow job runs install-mnemosyne-cli.sh. \
             Nothing could satisfy a store read, so this is a provisioning regression rather than a \
             clean tree."
                .to_string(),
        );
    }
    let mut hook_text = String::new();
    let mut hooks: Vec<&String> = corpus
        .entries_in(&[".githooks/*"])
        .filter(|(path, entry)| {
            entry.is_blob()
                && path
                    .strip_prefix(".githooks/")
                    .is_some_and(|name| !name.contains('/'))
        })
        .map(|(path, _)| path)
        .collect();
    hooks.sort();
    for hook in hooks {
        hook_text.push_str(file_text(corpus, hook)?.unwrap_or(""));
    }
    let mut importers: Vec<(&str, &str)> = Vec::new();
    for name in tree.known.keys().filter(|n| n.ends_with(".py")) {
        importers.push((name, tree.text(name)?));
    }

    let mut findings: Vec<String> = Vec::new();
    let mut mapped: Vec<(String, String)> = Vec::new();
    let mut off_lane: Vec<String> = Vec::new();
    for reader in &readers {
        let owning: Vec<&str> = lane_reach
            .iter()
            .filter(|(_, reached)| reached.contains(reader))
            .map(|(lane, _)| *lane)
            .collect();
        if owning.is_empty() {
            let stem = reader.strip_suffix(".py").unwrap_or(reader);
            let import = Re::new(&format!(r"\bimport {}\b", pyre::escape(stem)), pyre::NONE);
            let imported = importers
                .iter()
                .any(|(other, text)| other != reader && import.is_match(text));
            let hooked = hook_text.contains(reader.as_str());
            if imported || hooked {
                let why = if imported {
                    "imported as a module"
                } else {
                    "run by a git hook"
                };
                off_lane.push(format!("{reader} ({why})"));
                continue;
            }
            findings.push(format!(
                "{reader}: reads the store and NO run-ci lane invokes it, and it is neither \
                 imported as a module nor run by a git hook. A gate nothing runs cannot fail"
            ));
            continue;
        }
        let through_the_tool = needs_the_reader(tree.text(reader)?);
        for lane in owning {
            mapped.push((reader.clone(), lane.to_string()));
            let layer = Re::new(&format!(r"--layer {}\b", pyre::escape(lane)), pyre::NONE);
            let hosted: Vec<&(String, &str)> = provisioning
                .iter()
                .filter(|(_, block)| layer.is_match(block))
                .collect();
            if !through_the_tool {
                continue;
            }
            if hosted.is_empty() {
                findings.push(format!(
                    "{reader}: runs in lane {lane}, which no hosted workflow job that installs \
                     mnemosyne-cli runs. Hosted CI would reach its store read with no store \
                     reader provisioned -- the R311y743 shape"
                ));
                continue;
            }
            let armed = hosted.iter().any(|(_, block)| {
                split(&STEP, block)
                    .iter()
                    .any(|step| layer.is_match(step) && REQUIRE_ENV.is_match(step))
            });
            if !armed {
                let names: Vec<&str> = hosted.iter().map(|(name, _)| name.as_str()).collect();
                findings.push(format!(
                    "{reader}: lane {lane} runs on provisioning job(s) {} but that step sets no \
                     WZ_*_REQUIRE. A lane that SKIPs where its input IS provisioned is a \
                     provisioning regression wearing a green badge",
                    names.join(", ")
                ));
            }
        }
    }
    if !findings.is_empty() {
        findings.sort();
        report.code = 1;
        report.err("Layer C0 FAIL: store-reading gate(s) not provisioned:");
        for f in findings {
            report.err(format!("    - {f}"));
        }
        return Ok(report);
    }
    report.out(format!(
        "  store-reader lane gate: {} store-reading script(s), {} lane binding(s), all \
         provisioned and armed",
        readers.len(),
        mapped.len()
    ));
    mapped.sort();
    for (reader, lane) in mapped {
        report.out(format!("    {reader} -> lane {lane}"));
    }
    off_lane.sort();
    for entry in off_lane {
        report.out(format!("    {entry} -- off the lane space by construction"));
    }
    Ok(report)
}

fn run(cx: &Context) -> Report {
    match cx.corpus().map_err(|e| e.to_string()).and_then(check) {
        Ok(report) => report,
        Err(e) => Report::refused(format!("store-reader lane gate FAIL: {e}")),
    }
}

/// The gate.
pub struct StoreReaderLaneLint;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &StoreReaderLaneLint;

impl Gate for StoreReaderLaneLint {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify store_reader_lane_lint")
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
        run(cx)
    }

    /// The script has no selftest: `--selftest` runs its check.
    fn selftest(&self, cx: &Context) -> Report {
        run(cx)
    }

    /// The script reads no argument.
    fn main(&self, cx: &Context, _argv: &[String]) -> Report {
        run(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "store_reader_lane_lint");
    }

    const RUNCI_TEXT: &str = "#!/usr/bin/env bash\n\
        layer_a5() {\n    python3 scripts/lib/store_gate.py --check\n    # python3 scripts/lib/noted.py\n}\n\
        layer_x() {\n    bash scripts/helper.sh\n}\n\
        run_layer A5 layer_a5\nrun_layer X layer_x\n";
    const CI_TEXT: &str = "jobs:\n  ci:\n    steps:\n      - name: build\n        run: cargo build\n\
        \x20 store:\n    steps:\n      - name: install\n        run: bash scripts/install-mnemosyne-cli.sh\n\
        \x20     - name: lane\n        env:\n          WZ_A5_REQUIRE: 1\n        run: bash scripts/run-ci.sh --layer A5\n";

    fn tree(extra: &[(&str, &str)], ci: &str) -> Corpus {
        tree_running(RUNCI_TEXT, extra, ci)
    }

    fn tree_running(runci: &str, extra: &[(&str, &str)], ci: &str) -> Corpus {
        let mut files: Vec<(String, String)> = vec![
            (RUNCI.to_string(), runci.to_string()),
            (HOSTED_WORKFLOWS[0].to_string(), ci.to_string()),
            (HOSTED_WORKFLOWS[1].to_string(), "jobs: {}\n".to_string()),
            (HOSTED_WORKFLOWS[2].to_string(), "jobs: {}\n".to_string()),
            (
                "scripts/lib/store_gate.py".to_string(),
                "\"\"\"Reads the store.\"\"\"\nimport subprocess\nsubprocess.run([\"mnemosyne-cli\", \"query\"])\n"
                    .to_string(),
            ),
            (
                "scripts/helper.sh".to_string(),
                "echo helper\npython3 scripts/lib/user.py\n".to_string(),
            ),
            (
                "scripts/install-mnemosyne-cli.sh".to_string(),
                "cargo install mnemosyne-cli\n".to_string(),
            ),
        ];
        files.extend(extra.iter().map(|(p, t)| (p.to_string(), t.to_string())));
        Corpus::in_memory(files)
    }

    #[test]
    fn store_reader_lane_maps_an_armed_reader() {
        let report = check(&tree(&[], CI_TEXT)).unwrap();
        assert_eq!(report.code, 0, "{}", report.stderr);
        assert_eq!(
            report.stdout,
            "  store-reader lane gate: 1 store-reading script(s), 1 lane binding(s), all \
             provisioned and armed\n    store_gate.py -> lane A5\n"
        );
    }

    #[test]
    fn store_reader_lane_refuses_an_unarmed_step() {
        let ci = CI_TEXT.replace(
            "          WZ_A5_REQUIRE: 1\n",
            "          # WZ_A5_REQUIRE: is why\n",
        );
        let report = check(&tree(&[], &ci)).unwrap();
        assert_eq!(report.code, 1);
        assert_eq!(
            report.stderr,
            "Layer C0 FAIL: store-reading gate(s) not provisioned:\n    - store_gate.py: lane A5 \
             runs on provisioning job(s) ci.yml:store but that step sets no WZ_*_REQUIRE. A lane that \
             SKIPs where its input IS provisioned is a provisioning regression wearing a green \
             badge\n"
        );
    }

    #[test]
    fn store_reader_lane_refuses_a_lane_no_provisioning_job_runs() {
        let ci = CI_TEXT.replace("--layer A5", "--layer A6");
        let report = check(&tree(&[], &ci)).unwrap();
        assert!(report.stderr.contains(
            "store_gate.py: runs in lane A5, which no hosted workflow job that installs"
        ));
    }

    #[test]
    fn store_reader_lane_places_readers_off_the_lane_space() {
        let extra = [
            (
                "scripts/lib/inventory_kinds.py",
                "def kinds():\n    return run(['mnemosyne-cli', 'query'])\n",
            ),
            ("scripts/lib/user.py", "import inventory_kinds\n"),
            ("scripts/hooked.sh", "mnemosyne-cli validate-workspace\n"),
            (".githooks/pre-commit", "bash scripts/hooked.sh\n"),
            (
                "scripts/lib/orphan.py",
                "# mnemosyne-cli is only named here\nopen('docs/.atomic/workspace.atomic.json')\n",
            ),
        ];
        let report = check(&tree(&extra, CI_TEXT)).unwrap();
        assert_eq!(report.code, 1);
        assert_eq!(
            report.stderr,
            "Layer C0 FAIL: store-reading gate(s) not provisioned:\n    - orphan.py: reads the \
             store and NO run-ci lane invokes it, and it is neither imported as a module nor run \
             by a git hook. A gate nothing runs cannot fail\n"
        );
        let placed = check(&tree(&extra[..4], CI_TEXT)).unwrap();
        assert_eq!(placed.code, 0, "{}", placed.stderr);
        assert_eq!(
            placed.stdout,
            "  store-reader lane gate: 4 store-reading script(s), 2 lane binding(s), all \
             provisioned and armed\n    store_gate.py -> lane A5\n    user.py -> lane X\n    \
             hooked.sh (run by a git hook) -- off the lane space by construction\n    \
             inventory_kinds.py (imported as a module) -- off the lane space by construction\n"
        );
    }

    /// A lane that runs its reader under the interpreter's own options (`python3 -I`, as
    /// run-ci.sh runs the scripts of scripts/lib) invokes it. Turned red by an invocation pattern
    /// that takes the option for the script's path and finds no reader the lane runs.
    #[test]
    fn store_reader_lane_reads_an_invocation_with_interpreter_options() {
        let runci = RUNCI_TEXT.replace(
            "python3 scripts/lib/store_gate.py --check",
            "python3 -I -B scripts/lib/store_gate.py --check",
        );
        let report = check(&tree_running(&runci, &[], CI_TEXT)).unwrap();
        assert_eq!(report.code, 0, "{}", report.stderr);
        assert!(
            report.stdout.contains("store_gate.py -> lane A5"),
            "{}",
            report.stdout
        );
    }

    /// A table under scripts/lib that names a store reader (a budget row keyed by its file
    /// name) is data and reads nothing. Turned red by a corpus that takes every file of
    /// scripts/lib for a script.
    #[test]
    fn store_reader_lane_reads_a_table_beside_the_scripts_as_no_reader() {
        let extra = [(
            "scripts/lib/tool_budgets.toml",
            "[tool.\"inventory_kinds.py\"]\nmnemosyne-cli = 1\n",
        )];
        let report = check(&tree(&extra, CI_TEXT)).unwrap();
        assert_eq!(report.code, 0, "{}", report.stderr);
        assert!(!report.stdout.contains("tool_budgets"), "{}", report.stdout);
    }

    #[test]
    fn store_reader_lane_reads_prose_as_no_read() {
        assert!(!reads_the_store(
            "\"\"\"\nmnemosyne-cli\n\"\"\"\n# mnemosyne-cli\n"
        ));
        assert!(!needs_the_reader("bash scripts/install-mnemosyne-cli.sh\n"));
        assert!(reads_the_store("x = 'workspace.atomic.json'\n"));
        assert!(!needs_the_reader("x = 'workspace.atomic.json'\n"));
    }

    #[test]
    fn store_reader_lane_refuses_an_unreadable_input() {
        let corpus = Corpus::in_memory([(RUNCI, RUNCI_TEXT)]);
        let report = check(&corpus).unwrap();
        assert_eq!(
            report.stderr,
            "store-reader lane gate FAIL: .github/workflows/ci.yml not found (wrong cwd?)\n"
        );
        let empty = check(&tree(&[], "jobs:\n  ci:\n    steps: []\n")).unwrap();
        assert!(empty
            .stderr
            .starts_with("store-reader lane gate FAIL: no hosted workflow job runs"));
    }

    #[test]
    fn store_reader_lane_splits_as_re_split_does() {
        let parts = split(&CI_JOB, "jobs:\n  a:\n    x: 1\n  b:\n");
        assert_eq!(parts, vec!["jobs:\n", "a:\n    x: 1\n", "b:\n"]);
    }
}
