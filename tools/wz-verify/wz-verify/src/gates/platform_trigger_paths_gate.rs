// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `platform-trigger-paths`: the platform workflow's `on.push.paths` covers every workspace
//! package its lane crates build.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! platform_trigger_paths_gate`. It is the port of the script of the same name, whose output it
//! gave byte for byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! The platform lane judges every change to a crate it builds. It does so in one of two ways.
//!
//! A push starts it: the lane's own crates are the `crates/<dir>/**` entries of
//! `.github/workflows/platform.yml`'s `on.push.paths`; every workspace package in their normal,
//! build and dev dependency trees (`cargo tree -e normal,build,dev`) must be covered by a listed
//! path, and a submodule carrying a crate is covered by its root. A required directory with no
//! covering path is a finding naming the line to add; no lane crate, or a tree walk that fails, is
//! a failure.
//!
//! Or no push starts it, and its night does: with no push path list the workflow must be a night
//! of the night dispatcher's table (`scripts/lib/nights.json`) dispatched over both hosts and every
//! target of their legs (`host` "both", `only` ""), so that each run of it builds the whole tree
//! once `main` has moved. A schedule is not that: GitHub delays scheduled events and drops some,
//! and from 2026-12-04 to 2026-12-08 this workflow's was given 1 run of 4
//! (docs/design/hosted-verdict-flow.md, 2.4). That the workflow takes the dispatch and names the
//! night as the dispatcher reads it is `night_dispatch.py --check`'s.
//!
//! # Differences from the script
//!
//! 1. The workflow is the corpus's file, and `cargo metadata` and `cargo tree` are the corpus's
//!    runs ([`Corpus::cargo_metadata`], [`Corpus::cargo_tree`]), each run once per process; the
//!    manifest is named by the corpus's root, which is also the root the tree's lines are read
//!    against, as the script names both by its own.
//! 2. A workflow that is missing or not UTF-8, a metadata answer that is not JSON or has no
//!    `packages`, or a corpus with no work tree ends with one line on stderr, exit 1, where the
//!    script dies with a traceback (exit 1).

use std::collections::BTreeMap;
use std::sync::LazyLock;

use wz_corpus::argparse::{Arg, Cli, Group};
use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

use crate::gate::{prog, Context, Gate, Origin, Reads, Report};
use crate::text::py_str_list;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[".github/workflows/platform.yml", "scripts/lib/nights.json"],
    env: &[],
    outside: &[],
};

pub const WORKFLOW: &str = ".github/workflows/platform.yml";

/// The night dispatcher's table of nights, and the name it knows this workflow by.
pub const NIGHTS_TABLE: &str = "scripts/lib/nights.json";
const NIGHT_WORKFLOW: &str = "platform.yml";

/// The path list under `on: push: paths:`; a quoted entry per line.
static PATH_ENTRY: LazyLock<Re> = LazyLock::new(|| Re::new(r#"^\s*-\s*"([^"]+)"\s*$"#, pyre::NONE));
static ON_LINE: LazyLock<Re> = LazyLock::new(|| Re::new(r"^on:\s*$", pyre::NONE));
static LANE_ENTRY: LazyLock<Re> = LazyLock::new(|| Re::new(r"crates/[^/*]+/\*\*", pyre::NONE));

/// `push_paths`: the entries of `on.push.paths`, the block cut by indentation.
pub fn push_paths(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let (mut in_push, mut in_paths) = (false, false);
    let mut paths_indent: isize = -1;
    for line in py::splitlines(text) {
        let stripped = py::strip(line);
        if stripped.is_empty() || stripped.starts_with('#') {
            continue;
        }
        let indent = (line.chars().count() - py::lstrip(line).chars().count()) as isize;
        if ON_LINE.match_(line).is_some() {
            in_push = false;
            continue;
        }
        if stripped == "push:" {
            (in_push, in_paths) = (true, false);
            continue;
        }
        if in_push && stripped == "paths:" {
            (in_paths, paths_indent) = (true, indent);
            continue;
        }
        if in_paths {
            if indent <= paths_indent {
                break;
            }
            if let Some(m) = PATH_ENTRY.match_(line) {
                out.push(m.g(1).to_string());
            }
        }
    }
    out
}

/// `whole_night`: whether the table of nights dispatches the workflow as a night over both hosts
/// and every target of their legs; the error says what is not so.
pub fn whole_night(table: &str) -> Result<(), String> {
    let doc: serde_json::Value =
        serde_json::from_str(table).map_err(|e| format!("{NIGHTS_TABLE} is not JSON ({e})"))?;
    let nights = doc
        .get("nights")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| format!("{NIGHTS_TABLE} holds no `nights` list"))?;
    let night = nights
        .iter()
        .find(|n| n.get("workflow").and_then(serde_json::Value::as_str) == Some(NIGHT_WORKFLOW))
        .ok_or_else(|| format!("{NIGHTS_TABLE} names no night of {NIGHT_WORKFLOW}"))?;
    let input = |name: &str| {
        night
            .get("inputs")
            .and_then(|inputs| inputs.get(name))
            .and_then(serde_json::Value::as_str)
    };
    match (input("host"), input("only")) {
        (Some("both"), Some("")) => Ok(()),
        (host, only) => Err(format!(
            "{NIGHTS_TABLE} dispatches the night of {NIGHT_WORKFLOW} with host {} and only {}, \
             and a night narrowed by either builds less than the whole tree; dispatch it with \
             host \"both\" and only \"\"",
            host.map_or("(none)".to_string(), |h| format!("{h:?}")),
            only.map_or("(none)".to_string(), |o| format!("{o:?}")),
        )),
    }
}

/// `covers`: whether some entry makes a change under `directory` trigger the lane.
pub fn covers(entries: &[String], directory: &str) -> bool {
    entries.iter().any(|entry| {
        let base = entry.strip_suffix("/**").unwrap_or(entry);
        directory == base
            || directory
                .strip_prefix(base)
                .is_some_and(|rest| rest.starts_with('/'))
    })
}

/// `lane_crate_dirs`: `crates/<dir>` for every `crates/<dir>/**` entry, sorted.
pub fn lane_crate_dirs(entries: &[String]) -> Vec<String> {
    let mut dirs: Vec<String> = entries
        .iter()
        .filter(|e| LANE_ENTRY.fullmatch(e).is_some())
        .map(|e| e[..e.len() - "/**".len()].to_string())
        .collect();
    dirs.sort();
    dirs.dedup();
    dirs
}

/// The first `n` characters, as a slice `[:n]` takes them.
fn head(text: &str, n: usize) -> &str {
    match text.char_indices().nth(n) {
        Some((at, _)) => &text[..at],
        None => text,
    }
}

/// `Path(p).relative_to(root).as_posix()` for a path the script builds from `root`: none when
/// it is not under it.
fn relative_to(path: &str, root: &str) -> Option<String> {
    if path == root {
        return Some(".".to_string());
    }
    let rest = path.strip_prefix(root)?.strip_prefix('/')?;
    let parts: Vec<&str> = rest
        .split('/')
        .filter(|p| !p.is_empty() && *p != ".")
        .collect();
    Some(if parts.is_empty() {
        ".".to_string()
    } else {
        parts.join("/")
    })
}

/// Directory -> package name for every package `cargo metadata` printed under `root`.
pub fn name_of_dir(
    root: &str,
    metadata: &serde_json::Value,
) -> Result<BTreeMap<String, String>, String> {
    let packages = metadata
        .get("packages")
        .and_then(serde_json::Value::as_array)
        .ok_or("KeyError: 'packages'")?;
    let mut out = BTreeMap::new();
    for pkg in packages {
        let (Some(manifest), Some(name)) = (
            pkg.get("manifest_path").and_then(serde_json::Value::as_str),
            pkg.get("name").and_then(serde_json::Value::as_str),
        ) else {
            return Err("a package carries no manifest_path or name".to_string());
        };
        let parent = manifest.rsplit_once('/').map_or("", |(dir, _)| dir);
        if let Some(dir) = relative_to(parent, root) {
            out.insert(dir, name.to_string());
        }
    }
    Ok(out)
}

/// Directory -> package name for every workspace package a `cargo tree --prefix none` listing
/// prints under `root`.
pub fn tree_dirs(root: &str, listing: &str) -> BTreeMap<String, String> {
    let line_re = Re::new(
        &format!(r"^(\S+) v\S+ \(({}/[^)]*)\)", pyre::escape(root)),
        pyre::NONE,
    );
    let mut out = BTreeMap::new();
    for line in py::splitlines(listing) {
        if let Some(m) = line_re.match_(py::strip(line)) {
            if let Some(dir) = relative_to(m.g(2), root) {
                out.insert(dir, m.g(1).to_string());
            }
        }
    }
    out
}

/// `required_dirs`: directory -> package for every workspace package in the lane crates' trees,
/// and the errors met reading them.
fn required_dirs(
    corpus: &Corpus,
    root: &str,
    lane_dirs: &[String],
) -> Result<(BTreeMap<String, String>, Vec<String>), String> {
    let manifest = format!("{root}/Cargo.toml");
    let meta = corpus
        .cargo_metadata(
            "",
            &[
                "--format-version",
                "1",
                "--no-deps",
                "--manifest-path",
                &manifest,
            ],
        )
        .map_err(|e| e.to_string())?;
    if meta.code != Some(0) {
        return Ok((
            BTreeMap::new(),
            vec![format!(
                "cargo metadata failed: {}",
                head(py::strip(&meta.stderr), 300)
            )],
        ));
    }
    let names = name_of_dir(root, meta.json()?)?;
    let mut errors = Vec::new();
    let mut found = BTreeMap::new();
    for directory in lane_dirs {
        let Some(name) = names.get(directory) else {
            errors.push(format!("{directory}: no workspace package lives there"));
            continue;
        };
        let run = corpus
            .cargo_tree(
                "",
                &[
                    // An answer the machine keeps while no manifest moves.
                    "--locked",
                    "--manifest-path",
                    &manifest,
                    "-p",
                    name,
                    "-e",
                    "normal,build,dev",
                    "--prefix",
                    "none",
                    "--color",
                    "never",
                ],
            )
            .map_err(|e| e.to_string())?;
        if run.code != Some(0) {
            errors.push(format!(
                "cargo tree -p {name} failed: {}",
                head(py::strip(&run.stderr), 300)
            ));
            continue;
        }
        found.extend(tree_dirs(root, &run.stdout));
    }
    Ok((found, errors))
}

/// `findings`: every required directory no entry covers, with the line to add.
pub fn findings(entries: &[String], required: &BTreeMap<String, String>) -> Vec<String> {
    required
        .iter()
        .filter(|(directory, _)| !covers(entries, directory))
        .map(|(directory, name)| {
            let root = if directory.starts_with("vendor/sce/") {
                "vendor/sce".to_string()
            } else {
                format!("{directory}/**")
            };
            format!(
                "`{name}` ({directory}) is built by the lane and no `paths:` entry covers it; \
                 add `- \"{root}\"`"
            )
        })
        .collect()
}

fn check_into(cx: &Context, report: &mut Report) -> Result<u8, String> {
    let corpus = cx.corpus().map_err(|e| e.to_string())?;
    let text = match corpus.text(WORKFLOW) {
        Ok(Some(text)) => text,
        Ok(None) => return Err(format!("{WORKFLOW}: no such file in the tree")),
        Err(e) => return Err(e.to_string()),
    };
    let entries = push_paths(text);
    if entries.is_empty() {
        let table = match corpus.text(NIGHTS_TABLE) {
            Ok(Some(table)) => table,
            Ok(None) => return Err(format!("{NIGHTS_TABLE}: no such file in the tree")),
            Err(e) => return Err(e.to_string()),
        };
        return Ok(match whole_night(table) {
            Ok(()) => {
                report.out(format!(
                    "platform-trigger-paths: ok -- {WORKFLOW} has no push path list and is a \
                     night of {NIGHTS_TABLE} over the whole tree: no path list is owed"
                ));
                0
            }
            Err(why) => {
                report.err(format!(
                    "platform-trigger-paths: FAIL -- {WORKFLOW} has no push path list, so no \
                     push runs it, and no whole night does: {why}"
                ));
                1
            }
        });
    }
    let lane = lane_crate_dirs(&entries);
    if lane.is_empty() {
        report.err(format!(
            "platform-trigger-paths: FAIL -- no `crates/<dir>/**` entry read from {WORKFLOW}; \
             the gate lost its subject and must not pass over an empty population"
        ));
        return Ok(1);
    }
    let root = corpus
        .root()
        .ok_or("cargo reads a work tree, and this corpus has none")?
        .display()
        .to_string();
    let (required, errors) = required_dirs(corpus, &root, &lane)?;
    if !errors.is_empty() || required.is_empty() {
        let errors = if errors.is_empty() {
            vec!["the dependency trees held no workspace package".to_string()]
        } else {
            errors
        };
        for e in errors {
            report.err(format!("platform-trigger-paths: FAIL -- {e}"));
        }
        return Ok(1);
    }
    let bad = findings(&entries, &required);
    if !bad.is_empty() {
        report.err(
            "platform-trigger-paths: FAIL -- the Platform workflow would not run for a change to \
             a crate it builds:",
        );
        for b in &bad {
            report.err(format!("  - {b}"));
        }
        return Ok(1);
    }
    report.out(format!(
        "platform-trigger-paths: ok -- {} lane crate(s), {} workspace package(s) in their \
         dependency trees, every one covered by a `paths:` entry",
        lane.len(),
        required.len()
    ));
    Ok(0)
}

fn check(cx: &Context) -> Report {
    let mut report = Report::default();
    match check_into(cx, &mut report) {
        Ok(code) => report.code = code,
        Err(e) => {
            report.err(e);
            report.code = 1;
        }
    }
    report
}

const NIGHTS_SAMPLE: &str = concat!(
    "{\"nights\": [\n",
    "  {\"workflow\": \"nightly.yml\", \"inputs\": {}, \"title\": null, \"event\": null},\n",
    "  {\"workflow\": \"platform.yml\", \"inputs\": {\"host\": \"both\", \"only\": \"\"},\n",
    "   \"title\": \"Platform night\", \"event\": \"workflow_dispatch\"}\n",
    "]}\n",
);

const WORKFLOW_SAMPLE: &str = concat!(
    "name: Platform\n",
    "on:\n",
    "  push:\n",
    "    branches: [main]\n",
    "    paths:\n",
    "      - \".github/workflows/platform.",
    "yml\"\n",
    "      - \"crates/alpha/**\"\n",
    "      - \"crates/beta/**\"\n",
    "      - \"vendor/sce\"\n",
    "      - \"rust-toolchain.",
    "toml\"\n",
    "  workflow_dispatch:\n",
    "    inputs:\n",
    "      host:\n",
    "        description: \"Which host to run\"\n",
);

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

fn py_bool(b: bool) -> &'static str {
    if b {
        "True"
    } else {
        "False"
    }
}

/// The selftest's checks: each its name, whether it held, and the `repr` of what it got and
/// wanted.
fn checks() -> Vec<(&'static str, bool, String, String)> {
    let mut out = Vec::new();
    let mut list = |name, got: Vec<String>, want: Vec<String>| {
        out.push((name, got == want, py_str_list(&got), py_str_list(&want)));
    };
    let entries = push_paths(WORKFLOW_SAMPLE);
    list(
        "the path list is cut at the end of its block",
        entries.clone(),
        strings(&[
            concat!(".github/workflows/platform.", "yml"),
            "crates/alpha/**",
            "crates/beta/**",
            "vendor/sce",
            concat!("rust-toolchain.", "toml"),
        ]),
    );
    list(
        "lane crates are the crates/<dir>/** entries",
        lane_crate_dirs(&entries),
        strings(&["crates/alpha", "crates/beta"]),
    );
    list(
        "a workflow with no path list reads as empty, which the check refuses",
        lane_crate_dirs(&push_paths("name: x\non:\n  push:\n    branches: [main]\n")),
        Vec::new(),
    );
    let bad = findings(
        &entries,
        &[
            ("crates/alpha", "alpha"),
            ("crates/gamma", "gamma"),
            ("vendor/other/x", "other"),
        ]
        .iter()
        .map(|(d, n)| (d.to_string(), n.to_string()))
        .collect(),
    );
    let flags: Vec<(&'static str, bool, bool)> = vec![
        (
            "workflow_dispatch descriptions are not paths",
            entries.iter().any(|e| e.contains("Which host")),
            false,
        ),
        (
            "a listed crate is covered",
            covers(&entries, "crates/alpha"),
            true,
        ),
        (
            "a file under a listed crate is covered",
            covers(&entries, "crates/alpha/src"),
            true,
        ),
        (
            "a sibling with a longer name is NOT covered by a prefix",
            covers(&entries, "crates/alpha-test-support"),
            false,
        ),
        (
            "a submodule crate is covered by its root",
            covers(&entries, "vendor/sce/backends/rust/runtime"),
            true,
        ),
        (
            "an unlisted crate is not covered",
            covers(&entries, "crates/gamma"),
            false,
        ),
        (
            "the finding names the crate and the line to add",
            bad.iter()
                .find(|b| b.contains("gamma"))
                .is_some_and(|b| b.ends_with("add `- \"crates/gamma/**\"`")),
            true,
        ),
        (
            "a covered crate is not a finding",
            bad.iter().any(|b| b.contains("`alpha`")),
            false,
        ),
        (
            "an uncovered vendor path is a finding",
            bad.iter().any(|b| b.contains("`other`")),
            true,
        ),
        (
            "a night over both hosts and every target is whole",
            whole_night(NIGHTS_SAMPLE).is_ok(),
            true,
        ),
        (
            "a night narrowed to one host is not whole",
            whole_night(&NIGHTS_SAMPLE.replace("\"both\"", "\"macos\"")).is_ok(),
            false,
        ),
        (
            "a night narrowed to some targets is not whole",
            whole_night(&NIGHTS_SAMPLE.replace("\"only\": \"\"", "\"only\": \"a\"")).is_ok(),
            false,
        ),
        (
            "a table with no night of the workflow is refused",
            whole_night(&NIGHTS_SAMPLE.replace("platform.yml", "other.yml")).is_ok(),
            false,
        ),
    ];
    for (name, got, want) in flags {
        out.push((
            name,
            got == want,
            py_bool(got).to_string(),
            py_bool(want).to_string(),
        ));
    }
    // The order the checks are printed in.
    const ORDER: [&str; 16] = [
        "the path list is cut at the end of its block",
        "workflow_dispatch descriptions are not paths",
        "lane crates are the crates/<dir>/** entries",
        "a listed crate is covered",
        "a file under a listed crate is covered",
        "a sibling with a longer name is NOT covered by a prefix",
        "a submodule crate is covered by its root",
        "an unlisted crate is not covered",
        "the finding names the crate and the line to add",
        "a covered crate is not a finding",
        "an uncovered vendor path is a finding",
        "a workflow with no path list reads as empty, which the check refuses",
        "a night over both hosts and every target is whole",
        "a night narrowed to one host is not whole",
        "a night narrowed to some targets is not whole",
        "a table with no night of the workflow is refused",
    ];
    out.sort_by_key(|(name, ..)| ORDER.iter().position(|o| o == name));
    out
}

fn selftest() -> Report {
    let mut report = Report::default();
    let mut failures = Vec::new();
    for (name, ok, got, want) in checks() {
        let verdict = if ok {
            "ok".to_string()
        } else {
            format!("FAIL got {got} want {want}")
        };
        report.out(format!("  selftest -- {name}: {verdict}"));
        if !ok {
            failures.push(name);
        }
    }
    let tail = if failures.is_empty() {
        "OK".to_string()
    } else {
        format!("FAILED: {}", failures.join(", "))
    };
    report.out(format!("platform-trigger-paths selftest: {tail}"));
    report.code = u8::from(!failures.is_empty());
    report
}

const CLI: Cli = Cli::new(&[
    Arg::flag(&["--check"], "check"),
    Arg::flag(&["--selftest"], "selftest"),
])
.description(
    "R3355 (no register item) -- THE PLATFORM LANE MUST RUN WHEN A CRATE IT BUILDS CHANGES.",
)
.groups(&[Group {
    dests: &["check", "selftest"],
    required: true,
}]);

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &PlatformTriggerPaths;

/// The gate.
pub struct PlatformTriggerPaths;

impl Gate for PlatformTriggerPaths {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify platform_trigger_paths_gate")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn cli(&self) -> Cli {
        CLI
    }

    fn check(&self, cx: &Context) -> Report {
        check(cx)
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match CLI.parse(prog(self), argv) {
            Ok(args) if args.flag("selftest") => selftest(),
            Ok(_) => check(cx),
            Err(stop) => stop.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "platform_trigger_paths_gate");
    }

    #[test]
    fn platform_trigger_paths_selftest_holds() {
        let report = selftest();
        assert_eq!(report.code, 0, "{}", report.stdout);
        let lines: Vec<&str> = report.stdout.lines().collect();
        assert_eq!(lines.len(), 17);
        assert_eq!(
            lines[0],
            "  selftest -- the path list is cut at the end of its block: ok"
        );
        assert_eq!(
            lines[11],
            "  selftest -- a workflow with no path list reads as empty, which the check refuses: ok"
        );
        assert_eq!(
            lines[12],
            "  selftest -- a night over both hosts and every target is whole: ok"
        );
        assert_eq!(lines[16], "platform-trigger-paths selftest: OK");
    }

    #[test]
    fn platform_trigger_paths_reads_the_whole_night_from_the_table() {
        // Red if a narrowed night, a night whose inputs are left to the workflow's defaults, or a
        // table the gate cannot read is taken for a whole night.
        assert_eq!(whole_night(NIGHTS_SAMPLE), Ok(()));
        let one_host = whole_night(&NIGHTS_SAMPLE.replace("\"both\"", "\"windows\"")).unwrap_err();
        assert!(
            one_host.contains("with host \"windows\" and only \"\""),
            "{one_host}"
        );
        let defaults = whole_night(
            "{\"nights\": [{\"workflow\": \"platform.yml\", \"inputs\": {}, \"title\": null}]}",
        )
        .unwrap_err();
        assert!(
            defaults.contains("with host (none) and only (none)"),
            "{defaults}"
        );
        assert_eq!(
            whole_night("{\"nights\": [{\"workflow\": \"ci.yml\"}]}"),
            Err(format!("{NIGHTS_TABLE} names no night of platform.yml"))
        );
        assert_eq!(
            whole_night("{}"),
            Err(format!("{NIGHTS_TABLE} holds no `nights` list"))
        );
        assert!(whole_night("nights").unwrap_err().contains("is not JSON"));
    }

    #[test]
    fn platform_trigger_paths_reads_the_metadata_and_the_tree_against_the_root() {
        let metadata: serde_json::Value = serde_json::json!({"packages": [
            {"name": "alpha", "manifest_path": "/r/crates/alpha/Cargo.toml"},
            {"name": "far", "manifest_path": "/elsewhere/far/Cargo.toml"},
        ]});
        let names = name_of_dir("/r", &metadata).expect("reads");
        assert_eq!(names.get("crates/alpha").map(String::as_str), Some("alpha"));
        assert_eq!(names.len(), 1);
        assert_eq!(
            name_of_dir("/r", &serde_json::json!({})),
            Err("KeyError: 'packages'".to_string())
        );

        let listing = "alpha v0.1.0 (/r/crates/alpha)\n\
                       serde v1.0.0\n\
                       wz-codecs v0.1.0 (/r/crates/wz-codecs) (*)\n\
                       runtime v0.1.0 (/r/vendor/sce/backends/rust/runtime)\n\
                       other v0.1.0 (/rx/crates/other)\n";
        let dirs = tree_dirs("/r", listing);
        assert_eq!(
            dirs.keys().map(String::as_str).collect::<Vec<_>>(),
            [
                "crates/alpha",
                "crates/wz-codecs",
                "vendor/sce/backends/rust/runtime"
            ]
        );
        let entries = push_paths(WORKFLOW_SAMPLE);
        assert_eq!(
            findings(&entries, &dirs),
            [
                "`wz-codecs` (crates/wz-codecs) is built by the lane and no `paths:` entry covers \
              it; add `- \"crates/wz-codecs/**\"`"
            ]
        );
    }

    #[test]
    fn platform_trigger_paths_cuts_the_block_by_indentation() {
        let text = "on:\n  push:\n    paths:\n      - \"a/**\"\n      # a comment\n\n      - \"b\"\n    tags: [x]\n      - \"c\"\n";
        assert_eq!(push_paths(text), ["a/**", "b"]);
        let pull = "on:\n  pull_request:\n    paths:\n      - \"a/**\"\n";
        assert!(push_paths(pull).is_empty());
        assert_eq!(
            lane_crate_dirs(&strings(&[
                "crates/a/**",
                "crates/a/**",
                "crates/*/**",
                "crates/b/c/**"
            ])),
            ["crates/a"]
        );
    }

    #[test]
    fn platform_trigger_paths_requires_one_mode() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let report = GATE.main(&cx, &[]);
        assert_eq!(report.code, 2);
        assert!(report
            .stderr
            .ends_with("error: one of the arguments --check --selftest is required\n"));
        let report = GATE.main(&cx, &["--check".to_string(), "--selftest".to_string()]);
        assert_eq!(report.code, 2);
        assert!(report
            .stderr
            .ends_with("error: argument --selftest: not allowed with argument --check\n"));
    }
}
