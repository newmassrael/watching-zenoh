// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `archive-arm`: which build of zenoh-c upstream publishes is a derived fact with one home, and
//! every sentence of the tree that states it is adjudicated against it.
//!
//! The pre-push hook and `scripts/run-ci.sh` run this gate as `scripts/wz-verify.sh
//! zenoh_c_archive_arm`, in place of its script. The script stays for the modules that import it
//! (`bump_sweep`, `zenoh_c_census_arm_reach`, `zenoh_c_oracle_arms`), until they are ported.
//!
//! The port of `scripts/lib/zenoh_c_archive_arm.py`, whose docstring states the rule, the
//! population and why the fact is data bound to the pin. `--arm`, `--check`, `--derive` and
//! `--selftest` print what the script prints, on the same streams, with the same exit codes.
//!
//! Deliberate differences:
//!
//! 1. The population is the corpus's files with a prose suffix, not `git ls-files`: a file git
//!    does not ignore and nobody has added yet is read too. A tree with no such file reads the
//!    same.
//! 2. The declaration's `upstream_switch` rows are read from `deploy/wz-config.toml` with a TOML
//!    parser, not through `wz_config.load_decl`, which validates the whole declaration first: a
//!    declaration that fails that validation is that reader's gate's verdict, not this one's
//!    (as `crate::decl` reads the limit rows).
//! 3. Where the script dies on an exception it does not catch (no pin file, a manifest with no
//!    `[features]` table), it prints a traceback and exits 1; the port prints the last line of
//!    that traceback (`ValueError: <message>`) on stderr and exits 1.
//! 4. `--derive` reads the checkout and runs the resolver as the script does, from the disk and
//!    with `bash`, since neither is in the tree; an OS error it reports is worded
//!    `[Errno <n>] <reason>: '<path>'` from the error Rust is handed, which names the same errno.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use wz_corpus::argparse::{Arg, Cli};
use wz_corpus::py;
use wz_corpus::pyre::{self, Re};
use wz_corpus::trace::{Outside, LOCATION};
use wz_corpus::{Corpus, Read, Tracer};

use crate::gate::{prog, Context, Gate, Origin, Reads, Report};
use crate::pylib::artifact_root;
use crate::text::{py_str, py_str_list};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &["WZ_ARTIFACT_ROOT", "WZ_ZENOH_C_PREFIX", "WZ_ZENOH_C_REF"],
    outside: &[
        "the location of the tree",
        "the selftest's own checkout",
        "the zenoh-c checkout --ref names",
        "the zenoh-c oracle installed under --prefix",
    ],
};

/// What a run of the selftest alone reads (`Gate::selftest_reads`), as its run over this
/// repository traces it.
pub const SELFTEST_READS: Reads = Reads {
    graph: false,
    paths: &["scripts/zenoh-c-oracle.pin"],
    env: &[],
    outside: &["the location of the tree", "the selftest's own checkout"],
};

/// The release the arm was derived at.
pub const PIN: &str = "1.10.2";
/// The arm upstream's release workflow builds the published package with.
pub const ARCHIVE_ARM: &str = "unstable-shm";
/// The provisioning scripts' arm ids.
pub const ARMS: [&str; 4] = ["nounstable", "unstable", "nounstable-shm", "unstable-shm"];
/// The two axes and the CMake switch upstream's build drives each with.
const AXES: [(&str, &str); 2] = [
    ("UNSTABLE_API", "ZENOHC_BUILD_WITH_UNSTABLE_API"),
    ("SHARED_MEMORY", "ZENOHC_BUILD_WITH_SHARED_MEMORY"),
];
const EXCLUDED_PREFIXES: [&str; 4] = ["docs/.atomic/", "vendor/", "out/", "target/"];
/// The two manifest features that select an arm: the axis each moves and the sense.
const MANIFEST_FEATURES: [(&str, &str, bool); 2] = [
    ("zenoh-c-no-unstable-api", "UNSTABLE_API", false),
    ("zenoh-c-shared-memory", "SHARED_MEMORY", true),
];
/// The script whose module-level `CAPABILITY_FEATURES` and `ENGINE_FEATURES` hold the manifest
/// features that select no arm, each with its reason in a comment: one table, which this port
/// and the script's importers read alike and `retired_script_gate` declares as the script's data.
pub const SCRIPT: &str = "scripts/lib/zenoh_c_archive_arm.py";
/// The script's tables of the features that select no arm.
const UNARMED_TABLES: [&str; 2] = ["CAPABILITY_FEATURES", "ENGINE_FEATURES"];

/// The manifest features the script's tables say select no arm.
pub fn unarmed_features(label: &str, source: &str) -> Result<BTreeSet<String>, Raised> {
    let tree = wz_corpus::pyparse::parse(source)
        .map_err(|e| Raised::value(format!("{label} does not parse ({e})")))?;
    let mut out = BTreeSet::new();
    for name in UNARMED_TABLES {
        let items = crate::gates::retired_script_gate::assigned(&tree, name)
            .and_then(|value| crate::gates::retired_script_gate::string_items(&tree, value))
            .ok_or_else(|| {
                Raised::value(format!("{label}: {name} is no module-level set of strings"))
            })?;
        out.extend(items);
    }
    Ok(out)
}
pub const CAPI_C_MANIFEST: &str = "crates/wz-capi-c/Cargo.toml";
pub const RUNCI: &str = "scripts/run-ci.sh";
/// The tree paths the `zenoh-c` test fixture links the oracle's install and its source at
/// (scripts/lib/fixtures.toml), under the artifact root when one is set.
const PREFIX_TREE: &str = "target/zenoh-c";
const REF_TREE: &str = "target/zenoh-c-ref";
/// The build functions the lanes share, where the oracle's arm is chosen.
pub const BUILDS: &str = "scripts/lib/wz-builds.sh";
/// The selector: the features over the default that the installed header's arm takes.
const ORACLE_FN: &str = "wz_capi_c_over_default";
/// The words of every build of the drop-in in the oracle's arm, the selector's features among them.
const WORDS_FN: &str = "wz_capi_c_oracle_words";
pub const PIN_FILE: &str = "scripts/zenoh-c-oracle.pin";
const DECL: &str = "deploy/wz-config.toml";
const ZENOH_C_DROP_IN: &str = "wz-capi-c/";

static ARCHIVE_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"(?i)\barchives?\b|install-zenoh-c\.sh", pyre::NONE));
/// The same alternatives with no word boundary, in the `regex` crate's case folding (the one
/// fancy-regex hands `(?i)` to): a paragraph it does not match holds no sentence
/// [`ARCHIVE_RE`] matches, so it is not split.
static ARCHIVE_ANY: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"(?i)archive|install-zenoh-c\.sh").expect("a valid pattern")
});
static ARM_VOCAB_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        concat!(
            r"(?i)Z_FEATURE_UNSTABLE_API",
            r"|Z_FEATURE_SHARED_MEMORY",
            r"|zenoh-c-no-unstable-api",
            r"|zenoh-c-shared-memory",
            r"|(?<![\w-])no-?unstable(-shm)?(?![\w-])",
            r"|(?<![\w-])unstable(-shm)?(?![\w-])",
            r"|\bshared[- ]memory\b",
            r"|\bSHM\b",
        ),
        pyre::NONE,
    )
});
static ARM_ID_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"`(nounstable-shm|unstable-shm|nounstable|unstable)`",
        pyre::NONE,
    )
});
static ARM_TOKEN_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"(?<![\w-])(nounstable-shm|unstable-shm|nounstable|unstable)(?![\w-])",
        pyre::NONE,
    )
});
static Z_FEATURE_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"Z_FEATURE_(UNSTABLE_API|SHARED_MEMORY)", pyre::NONE));
static SENTENCE_SPLIT_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#"(?<=[\w)\]`\"*])[.?!]\s+(?=[A-Z(`*\[])"#, pyre::NONE));
static FEATURES_SECTION_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^\[features\]$(.*?)(?=^\[|\Z)", pyre::MS));
static FEATURE_LINE_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^([A-Za-z0-9_-]+)\s*=\s*\[(.*?)\]", pyre::MS));
static QUOTED_RE: LazyLock<Re> = LazyLock::new(|| Re::new(r#""([^"]+)""#, pyre::NONE));
static COMMENT_LINE_RE: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\s*#", pyre::NONE));
static TEST_CALL_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"cargo test -p wz-capi-c([^\n]*)", pyre::NONE));
static FEATURES_FLAG_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"--features\s+([A-Za-z0-9_,/-]+)", pyre::NONE));
static CLOSING_BRACE_RE: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\}$", pyre::M));
static MACRO_DEFINE_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^\s*#\s*define\s+(Z_FEATURE_[A-Z0-9_]+)\b", pyre::NONE));
static DIGEST_RE: LazyLock<Re> = LazyLock::new(|| Re::new(r"[0-9a-f]{64}", pyre::NONE));

/// What the script raises and does not catch: its class and its message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Raised {
    pub class: &'static str,
    pub message: String,
}

impl Raised {
    fn value(message: impl Into<String>) -> Raised {
        Raised {
            class: "ValueError",
            message: message.into(),
        }
    }

    /// The last line of the traceback Python prints for it.
    fn line(&self) -> String {
        format!("{}: {}", self.class, self.message)
    }
}

/// The two axes of an arm.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Axes {
    pub unstable: bool,
    pub shm: bool,
}

impl Axes {
    fn get(&self, axis: &str) -> bool {
        match axis {
            "UNSTABLE_API" => self.unstable,
            _ => self.shm,
        }
    }

    fn set(&mut self, axis: &str, on: bool) {
        match axis {
            "UNSTABLE_API" => self.unstable = on,
            _ => self.shm = on,
        }
    }
}

/// The id form the provisioning scripts use, from the two axes.
pub fn arm_id(unstable: bool, shm: bool) -> String {
    format!(
        "{}{}",
        if unstable { "unstable" } else { "nounstable" },
        if shm { "-shm" } else { "" }
    )
}

/// Invert [`arm_id`], by search rather than by a second table.
pub fn arm_axes(arm: &str) -> Option<Axes> {
    for unstable in [false, true] {
        for shm in [false, true] {
            if arm_id(unstable, shm) == arm {
                return Some(Axes { unstable, shm });
            }
        }
    }
    None
}

fn axes_of(arm: &str) -> Axes {
    arm_axes(arm).unwrap_or_else(|| panic!("not an arm id: {}", py_str(arm)))
}

/// `pathlib.PurePath.suffix` of a path.
fn suffix(path: &str) -> &str {
    let name = py::basename(path);
    match name.rfind('.') {
        Some(i) if i > 0 && i + 1 < name.len() => &name[i..],
        _ => "",
    }
}

/// The comment leaders that introduce prose in a file of `suffix`; none for a suffix out of the
/// population, and none at all for Markdown, which is prose throughout.
fn leaders(suffix: &str) -> Option<&'static [&'static str]> {
    Some(match suffix {
        ".rs" => &["//!", "///", "//"],
        ".c" | ".h" => &["//"],
        ".sh" | ".py" | ".toml" | ".yml" | ".yaml" => &["#"],
        ".md" => &[],
        _ => return None,
    })
}

/// Contiguous runs of prose lines, joined, with the leaders stripped.
pub fn prose_paragraphs(leaders: &[&str], text: &str) -> Vec<String> {
    let mut paragraphs = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    for line in py::splitlines(text) {
        let stripped = py::strip(line);
        let mut body: Option<&str> = None;
        if leaders.is_empty() {
            body = Some(stripped);
        } else {
            for leader in leaders {
                if let Some(rest) = stripped.strip_prefix(leader) {
                    body = Some(py::strip(rest));
                    break;
                }
            }
        }
        match body {
            Some(body) if !body.is_empty() => current.push(body),
            _ => {
                if !current.is_empty() {
                    paragraphs.push(current.join(" "));
                    current.clear();
                }
            }
        }
    }
    if !current.is_empty() {
        paragraphs.push(current.join(" "));
    }
    paragraphs
}

/// The sentences of a paragraph, stripped, the empty ones left out.
pub fn sentences(paragraph: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut last = 0;
    let mut pieces = Vec::new();
    for m in SENTENCE_SPLIT_RE.finditer(paragraph) {
        pieces.push(&paragraph[last..m.start()]);
        last = m.end();
    }
    pieces.push(&paragraph[last..]);
    for piece in pieces {
        let piece = py::strip(piece);
        if !piece.is_empty() {
            out.push(piece.to_string());
        }
    }
    out
}

/// The arm id sitting closest to a mention of the package.
pub fn nearest_arm_id(sentence: &str) -> Option<String> {
    let ids = ARM_ID_RE.finditer(sentence);
    if ids.is_empty() {
        return None;
    }
    let anchors = ARCHIVE_RE.finditer(sentence);
    if anchors.is_empty() {
        return None;
    }
    let gap = |m: &pyre::Caps, a: &pyre::Caps| -> usize {
        if m.end() <= a.start() {
            a.start() - m.end()
        } else if a.end() <= m.start() {
            m.start() - a.end()
        } else {
            0
        }
    };
    let distance = |m: &pyre::Caps| anchors.iter().map(|a| gap(m, a)).min().unwrap_or(0);
    let mut best = &ids[0];
    for m in &ids[1..] {
        if distance(m) < distance(best) {
            best = m;
        }
    }
    Some(best.g(1).to_string())
}

/// Every way a sentence disagrees with `arm`; empty when it agrees.
pub fn adjudicate(sentence: &str, arm: &str) -> Vec<String> {
    let mut faults = Vec::new();
    match nearest_arm_id(sentence) {
        None => faults.push(format!("states the arm without naming `{arm}`")),
        Some(nearest) if nearest != arm => faults.push(format!(
            "puts the `{nearest}` arm next to the package, not `{arm}`"
        )),
        Some(_) => {}
    }
    let axes = axes_of(arm);
    let macros: BTreeSet<String> = Z_FEATURE_RE.findall(sentence).into_iter().collect();
    for name in macros {
        if !axes.get(&name) {
            faults.push(format!(
                "names Z_FEATURE_{name}, which `{arm}` does not carry"
            ));
        }
    }
    faults
}

/// `(mentions, adjudicated, findings)` over files given as their path and their text.
pub fn scan(files: &[(String, String)], arm: &str) -> (usize, usize, Vec<String>) {
    let mut mentions = 0;
    let mut adjudicated = 0;
    let mut findings = Vec::new();
    for (path, text) in files {
        let Some(leaders) = leaders(suffix(path)) else {
            continue;
        };
        for paragraph in prose_paragraphs(leaders, text) {
            if !ARCHIVE_ANY.is_match(&paragraph) {
                continue;
            }
            for sentence in sentences(&paragraph) {
                if !ARCHIVE_RE.is_match(&sentence) {
                    continue;
                }
                mentions += 1;
                if !ARM_VOCAB_RE.is_match(&sentence) {
                    continue;
                }
                adjudicated += 1;
                for fault in adjudicate(&sentence, arm) {
                    let head: String = sentence.chars().take(200).collect();
                    findings.push(format!("{path}: {fault}\n      {head}"));
                }
            }
        }
    }
    (mentions, adjudicated, findings)
}

/// A features table: each feature, in the order the file states it first, and the list it
/// enables (the last statement's, as a dict keeps it).
pub type Table = Vec<(String, Vec<String>)>;

fn table_get<'t>(table: &'t Table, name: &str) -> Option<&'t Vec<String>> {
    table.iter().find(|(k, _)| k == name).map(|(_, v)| v)
}

/// The body of the manifest's `[features]` section, as the script's pattern finds it.
fn features_section(text: &str) -> Option<String> {
    FEATURES_SECTION_RE.search(text).map(|m| m.g(1).to_string())
}

/// The `[features]` table of the manifest `label` names.
pub fn features_table(label: &str, text: &str) -> Result<Table, Raised> {
    let Some(section) = features_section(text) else {
        return Err(Raised::value(format!("{label}: no [features] table")));
    };
    let mut table: Table = Vec::new();
    for m in FEATURE_LINE_RE.finditer(&section) {
        let list: Vec<String> = QUOTED_RE.findall(m.g(2));
        let name = m.g(1);
        match table.iter_mut().find(|(k, _)| k == name) {
            Some(slot) => slot.1 = list,
            None => table.push((name.to_string(), list)),
        }
    }
    Ok(table)
}

/// What `default` enables, transitively.
pub fn default_closure(table: &Table) -> BTreeSet<String> {
    let mut closure = BTreeSet::new();
    let mut pending: Vec<String> = table_get(table, "default").cloned().unwrap_or_default();
    while let Some(name) = pending.pop() {
        if closure.contains(&name) {
            continue;
        }
        if let Some(more) = table_get(table, &name) {
            pending.extend(more.iter().cloned());
        }
        closure.insert(name);
    }
    closure
}

/// The arm a build with exactly `enabled` features models.
pub fn arm_of(enabled: &BTreeSet<String>) -> String {
    let mut axes = Axes {
        unstable: true,
        shm: false,
    };
    for (feature, axis, sense) in MANIFEST_FEATURES {
        if enabled.contains(feature) {
            axes.set(axis, sense);
        }
    }
    arm_id(axes.unstable, axes.shm)
}

/// The manifest features a build must enable to be `arm`.
pub fn arm_features(arm: &str) -> BTreeSet<String> {
    let want = axes_of(arm);
    MANIFEST_FEATURES
        .iter()
        .filter(|(_, axis, sense)| want.get(axis) == *sense)
        .map(|(feature, _, _)| feature.to_string())
        .collect()
}

/// The arm the manifest's default feature set models, from the table itself.
pub fn manifest_default_arm(label: &str, text: &str) -> Result<String, Raised> {
    let table = features_table(label, text)?;
    for (feature, _, _) in MANIFEST_FEATURES {
        if table_get(&table, feature).is_none() {
            return Err(Raised::value(format!(
                "{label}: [features] has no `{feature}`"
            )));
        }
    }
    Ok(arm_of(&default_closure(&table)))
}

/// One shell function's body: `name() {` to the closing brace in column 0.
pub fn shell_function(label: &str, text: &str, name: &str) -> Result<String, String> {
    let head = Re::new(&format!(r"^{}\(\)\s*\{{\s*$", pyre::escape(name)), pyre::M);
    let Some(head) = head.search(text) else {
        return Err(format!("{label}: no function `{name}`"));
    };
    let rest = &text[head.end()..];
    let Some(tail) = CLOSING_BRACE_RE.search(rest) else {
        return Err(format!(
            "{label}: `{name}` has no closing brace in column 0"
        ));
    };
    Ok(rest[..tail.start()].to_string())
}

/// The feature set of every `cargo test -p wz-capi-c` invocation of `text`, its comment lines
/// dropped first.
pub fn capi_c_test_feature_sets(text: &str) -> Vec<BTreeSet<String>> {
    let kept: Vec<&str> = py::splitlines(text)
        .into_iter()
        .filter(|line| COMMENT_LINE_RE.match_(line).is_none())
        .collect();
    let text = kept.join("\n");
    TEST_CALL_RE
        .finditer(&text)
        .iter()
        .map(|call| {
            let mut feats = BTreeSet::new();
            for spelled in FEATURES_FLAG_RE.finditer(call.g(1)) {
                feats.extend(
                    spelled
                        .g(1)
                        .split(',')
                        .filter(|f| !f.is_empty())
                        .map(str::to_string),
                );
            }
            feats
        })
        .collect()
}

/// The version a zenoh-c source checkout says it is, from `version.txt`.
pub fn checkout_version(checkout: Outside<'_>, dir: &Path) -> Result<String, Raised> {
    let path = dir.join("version.txt");
    let text = read_text(checkout, &path)?;
    let text = py::strip(&text);
    if text.is_empty() {
        return Err(Raised::value(format!(
            "{}/version.txt is empty",
            pathlib_str(&dir.to_string_lossy())
        )));
    }
    Ok(text.to_string())
}

/// None when `seen` is the pin, else the FAIL text naming both numbers.
pub fn grade_checkout_version(seen: &str, dir: &str) -> Option<String> {
    if seen == PIN {
        return None;
    }
    Some(format!(
        "  archive-arm FAIL: this derivation read a zenoh-c {seen}\n    \
         checkout and the tree pins {PIN}. The files it parses are\n    \
         identical across some releases, so its answer cannot say\n    \
         which one it came from \u{2014} a derivation against the old\n    \
         upstream looks exactly like one against the new. Move the\n    \
         checkout to {PIN} (`git -C {dir} fetch --depth 1 origin\n    \
         tag {PIN} && git -C {dir} checkout {PIN}`) and re-run."
    ))
}

/// A file read as `Path.read_text(encoding="utf-8")` reads it, an OS error worded as Python
/// words it.
fn read_text(reader: Outside<'_>, path: &Path) -> Result<String, Raised> {
    let shown = pathlib_str(&path.to_string_lossy());
    let bytes = reader.read(path).map_err(|e| os_error(&e, &shown))?;
    let text = String::from_utf8(bytes).map_err(|e| Raised {
        class: "UnicodeDecodeError",
        message: format!("'utf-8' codec can't decode the bytes of {shown}: {e}"),
    })?;
    Ok(py::universal_newlines(&text))
}

/// An `OSError`'s message: `[Errno <n>] <reason>: '<path>'`.
fn os_error(e: &std::io::Error, path: &str) -> Raised {
    let said = e.to_string();
    let reason = match said.rfind(" (os error ") {
        Some(i) => said[..i].to_string(),
        None => said,
    };
    let class = match e.kind() {
        std::io::ErrorKind::NotFound => "FileNotFoundError",
        std::io::ErrorKind::PermissionDenied => "PermissionError",
        _ => "OSError",
    };
    Raised {
        class,
        message: match e.raw_os_error() {
            Some(errno) => format!("[Errno {errno}] {reason}: {}", py_str(path)),
            None => reason,
        },
    }
}

/// `str(pathlib.Path(p))`: empty and `.` parts dropped, a trailing `/` gone.
fn pathlib_str(p: &str) -> String {
    if p.is_empty() {
        return ".".to_string();
    }
    let lead = if p.starts_with("//") && !p.starts_with("///") {
        "//"
    } else if p.starts_with('/') {
        "/"
    } else {
        ""
    };
    let parts: Vec<&str> = p
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    let joined = format!("{lead}{}", parts.join("/"));
    if joined.is_empty() {
        ".".to_string()
    } else {
        joined
    }
}

/// The arm upstream's own release workflow builds the package with.
pub fn derive_from_upstream(checkout: Outside<'_>, dir: &Path) -> Result<String, Raised> {
    let shown = pathlib_str(&dir.to_string_lossy());
    let cmakelists = dir.join("CMakeLists.txt");
    let workflow = dir.join(".github").join("workflows").join("release.yml");
    if !checkout.is_file(&cmakelists) || !checkout.is_file(&workflow) {
        return Err(Raised {
            class: "FileNotFoundError",
            message: format!("{shown} is not a zenoh-c source checkout"),
        });
    }
    let cmake_shown = format!("{shown}/CMakeLists.txt");
    let workflow_shown = format!("{shown}/.github/workflows/release.yml");
    let cmake_text = read_text(checkout, &cmakelists)?;
    let mut values = Axes {
        unstable: false,
        shm: false,
    };
    for (axis, switch) in AXES {
        let re = Re::new(
            &format!(r"declare_cache_var\(\s*{switch}\s+(TRUE|FALSE|ON|OFF)\b"),
            pyre::NONE,
        );
        let Some(m) = re.search(&cmake_text) else {
            return Err(Raised::value(format!(
                "{cmake_shown}: no declared default for {switch}"
            )));
        };
        values.set(axis, matches!(m.g(1), "TRUE" | "ON"));
    }
    let workflow_text = read_text(checkout, &workflow)?;
    let lines: Vec<&str> = py::splitlines(&workflow_text)
        .into_iter()
        .filter(|line| line.contains("cmake") && line.contains("CPACK_PACKAGE_NAME"))
        .collect();
    if lines.is_empty() {
        return Err(Raised::value(format!(
            "{workflow_shown}: no packaging cmake invocation found"
        )));
    }
    let mut arms = BTreeSet::new();
    for line in lines {
        let mut seen = values;
        for (axis, switch) in AXES {
            let re = Re::new(&format!(r"-D{switch}=(ON|OFF|TRUE|FALSE)\b"), pyre::NONE);
            if let Some(m) = re.search(line) {
                seen.set(axis, matches!(m.g(1), "ON" | "TRUE"));
            }
        }
        arms.insert(arm_id(seen.unstable, seen.shm));
    }
    if arms.len() != 1 {
        let sorted: Vec<String> = arms.into_iter().collect();
        return Err(Raised::value(format!(
            "{workflow_shown}: packaging steps disagree on the arm: {}",
            py_str_list(&sorted)
        )));
    }
    Ok(arms.into_iter().next().unwrap_or_default())
}

/// The shared resolver of an installed oracle's arm.
const RESOLVER: &str = "scripts/lib/zenoh-c-oracle-arm.sh";
/// The zenoh-c checkout `--ref` names.
const CHECKOUT: &str = "the zenoh-c checkout --ref names";
/// The oracle installed under `--prefix`, as the resolver reads it.
const INSTALL: &str = "the zenoh-c oracle installed under --prefix";
/// The checkout the selftest writes in a directory of its own.
const FIXTURES: &str = "the selftest's own checkout";

/// The arm the installed oracle is, through the shared resolver.
fn derive_from_install(tracer: &Tracer, root: &Path, prefix: &str) -> Result<String, Raised> {
    // bash reads the resolver from the work tree's copy of it.
    tracer.record(Read::Path(RESOLVER.to_string()));
    let resolver = root.join(RESOLVER);
    let done = tracer
        .outside(INSTALL)
        .command("bash")
        .arg(&resolver)
        .arg(prefix)
        .stdin(std::process::Stdio::inherit())
        .output()
        .map_err(|e| os_error(&e, "bash"))?;
    let text = |b: &[u8]| py::universal_newlines(&py::decode_replace(b));
    if !done.status.success() {
        let said = text(&done.stderr);
        let said = py::strip(&said);
        return Err(Raised {
            class: "FileNotFoundError",
            message: if said.is_empty() {
                format!("no oracle at {prefix}")
            } else {
                said.to_string()
            },
        });
    }
    Ok(py::strip(&text(&done.stdout)).to_string())
}

/// `key`'s value in the pin file's text: its first `KEY=VALUE` line.
pub fn pin_value(text: &str, key: &str) -> Result<String, Raised> {
    let lead = format!("{key}=");
    for line in py::splitlines(text) {
        if let Some(value) = line.strip_prefix(&lead) {
            if !value.is_empty() {
                return Ok(value.to_string());
            }
            break;
        }
    }
    Err(Raised::value(format!(
        "{}: no {key}",
        py::basename(PIN_FILE)
    )))
}

/// One `[[upstream_switch]]` row of the declaration, as far as the arm rule reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Switch {
    pub original: Option<String>,
    pub macro_name: Option<String>,
    pub sense: Option<String>,
    pub anchor: String,
}

/// The declaration's `upstream_switch` rows.
fn decl_switches(corpus: &Corpus) -> Result<Vec<Switch>, Raised> {
    let table = corpus
        .toml(DECL)
        .map_err(|e| Raised::value(e.to_string()))?
        .ok_or_else(|| Raised {
            class: "FileNotFoundError",
            message: format!("[Errno 2] No such file or directory: {}", py_str(DECL)),
        })?;
    let rows = table
        .get("upstream_switch")
        .and_then(toml::Value::as_array)
        .cloned()
        .unwrap_or_default();
    Ok(rows
        .iter()
        .map(|row| {
            let field = |key: &str| {
                row.get(key)
                    .and_then(toml::Value::as_str)
                    .map(str::to_string)
            };
            Switch {
                original: field("original"),
                macro_name: field("macro"),
                sense: field("sense"),
                anchor: field("anchor").unwrap_or_default(),
            }
        })
        .collect())
}

/// The wz-capi-c features the declaration's rule adds for an installed zenoh-c whose
/// `zenoh_configure.h` is `header` (`wz_config.drop_in_arm`).
pub fn drop_in_arm(switches: &[Switch], header: &str) -> Vec<String> {
    let defined: BTreeSet<String> = py::splitlines(header)
        .into_iter()
        .filter_map(|line| MACRO_DEFINE_RE.match_(line).map(|m| m.g(1).to_string()))
        .collect();
    let mut out = Vec::new();
    for row in switches {
        let Some(name) = row.macro_name.as_deref() else {
            continue;
        };
        if row.original.as_deref() != Some("zenoh-c") {
            continue;
        }
        if defined.contains(name) != (row.sense.as_deref() == Some("inverse")) {
            let anchor = row.anchor.as_str();
            out.push(
                anchor
                    .strip_prefix(ZENOH_C_DROP_IN)
                    .unwrap_or(anchor)
                    .to_string(),
            );
        }
    }
    out
}

/// A `zenoh_configure.h` of an installed zenoh-c built on `arm`.
pub fn arm_header(arm: &str) -> String {
    let axes = axes_of(arm);
    AXES.iter()
        .filter(|(axis, _)| axes.get(axis))
        .map(|(axis, _)| format!("#define Z_FEATURE_{axis}\n"))
        .collect()
}

fn ticked(items: &[&str]) -> String {
    items
        .iter()
        .map(|a| format!("`{a}`"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn sorted_list(set: &BTreeSet<String>) -> String {
    py_str_list(&set.iter().collect::<Vec<_>>())
}

/// Where the default sits and what its divergence costs: `(rc, report, failures)`. `switches`
/// is asked for only once the selector is found, as the script loads the declaration then.
pub fn check_lattice(
    manifest: (&str, &str),
    runci: (&str, &str),
    builds: (&str, &str),
    unarmed: &BTreeSet<String>,
    switches: &dyn Fn() -> Result<Vec<Switch>, Raised>,
) -> Result<(u8, Vec<String>, Vec<String>), Raised> {
    let mut rc = 0;
    let mut report = Vec::new();
    let mut fail = Vec::new();
    let table = features_table(manifest.0, manifest.1)?;
    let declared: BTreeSet<&str> = table
        .iter()
        .map(|(k, _)| k.as_str())
        .filter(|k| *k != "default")
        .collect();
    let classified: BTreeSet<&str> = MANIFEST_FEATURES.iter().map(|(f, _, _)| *f).collect();
    for extra in declared
        .iter()
        .filter(|f| !classified.contains(*f) && !unarmed.contains(**f))
    {
        fail.push(format!(
            "  archive-arm FAIL: {CAPI_C_MANIFEST} declares `{extra}`, which\n    \
             MANIFEST_FEATURES does not classify. The arm lattice is sized from that\n    \
             table, so an unclassified feature makes it the wrong size: classify it,\n    \
             or move it out of this crate."
        ));
        rc = 1;
    }
    for gone in classified.iter().filter(|f| !declared.contains(*f)) {
        fail.push(format!(
            "  archive-arm FAIL: MANIFEST_FEATURES carries `{gone}` and the\n    \
             manifest no longer declares it."
        ));
        rc = 1;
    }
    let closure: BTreeSet<String> = default_closure(&table)
        .into_iter()
        .filter(|f| classified.contains(f.as_str()))
        .collect();
    let default_arm = arm_of(&closure);
    let mut lost: Vec<&str> = ARMS
        .iter()
        .copied()
        .filter(|arm| !arm_features(arm).is_superset(&closure))
        .collect();
    lost.sort();
    if !lost.is_empty() {
        fail.push(format!(
            "  archive-arm FAIL: the default feature set {} puts\n    \
             {} out of ADDITIVE reach -- those arms would need\n    \
             `--no-default-features`, and a dependent that enables the default takes\n    \
             it back. The default has to sit at the ORIGIN of every axis.",
            sorted_list(&closure),
            ticked(&lost)
        ));
        rc = 1;
    }
    let divergence: BTreeSet<String> = arm_features(ARCHIVE_ARM)
        .difference(&closure)
        .cloned()
        .collect();
    let legs = capi_c_test_feature_sets(runci.1);
    let paying = legs.iter().filter(|f| f.is_superset(&divergence)).count();
    if divergence.is_empty() {
        report.push(format!(
            "  archive-arm: the default models `{default_arm}`, the build upstream ships -- \
             nothing to price"
        ));
    } else if paying == 0 {
        fail.push(format!(
            "  archive-arm FAIL: the default models `{default_arm}`, upstream ships\n    \
             `{ARCHIVE_ARM}`, and no `cargo test -p wz-capi-c` leg in {RUNCI} enables\n    \
             {}. The divergence is accepted BECAUSE the other arm is\n    \
             exercised; with no leg running it, moving the default is the only\n    \
             honest option left.",
            sorted_list(&divergence)
        ));
        rc = 1;
    }
    let found = shell_function(builds.0, builds.1, ORACLE_FN)
        .and_then(|selector| Ok((selector, shell_function(builds.0, builds.1, WORDS_FN)?)));
    let selector = match found {
        Ok(bodies) => Some(bodies),
        Err(exc) => {
            fail.push(format!(
                "  archive-arm FAIL: {exc}. The selector is what turns an installed\n    \
                 header into a build; a selector this gate cannot find is one it cannot\n    \
                 grade."
            ));
            rc = 1;
            None
        }
    };
    if let Some((selector, words)) = selector {
        if !selector.contains("--drop-in-features c") {
            fail.push(format!(
                "  archive-arm FAIL: `{ORACLE_FN}` does not call `wz_config.py\n    \
                 --drop-in-features c`, so the arm it builds is not the one the\n    \
                 declaration's rule selects."
            ));
            rc = 1;
        }
        let rows = switches()?;
        let mut arms = ARMS;
        arms.sort();
        for arm in arms {
            let served: BTreeSet<String> =
                drop_in_arm(&rows, &arm_header(arm)).into_iter().collect();
            let want = arm_features(arm);
            if served != want {
                let missing: Vec<&String> = want.difference(&served).collect();
                let tail = match missing.first() {
                    Some(first) => format!(": it never adds\n    `--features {first}`."),
                    None => ".".to_string(),
                };
                fail.push(format!(
                    "  archive-arm FAIL: the declaration's rule serves an oracle on `{arm}` {},\n    \
                     and that arm is {}{tail}",
                    sorted_list(&served),
                    sorted_list(&want)
                ));
                rc = 1;
            }
        }
        if selector.contains("--no-default-features") || words.contains("--no-default-features") {
            fail.push(format!(
                "  archive-arm FAIL: `{ORACLE_FN}` or `{WORDS_FN}` uses `--no-default-features`.\n    \
                 Selecting an arm by SUBTRACTION means the default is no longer the\n    \
                 origin, and cargo hands a dependent the default back."
            ));
            rc = 1;
        }
    }
    report.push(format!(
        "  archive-arm: {} arm(s) from {} axis(es), all additively reachable from the default \
         {}; divergence {} run by {paying} of {} wz-capi-c test leg(s)",
        ARMS.len(),
        MANIFEST_FEATURES.len(),
        sorted_list(&closure),
        sorted_list(&divergence),
        legs.len()
    ));
    Ok((rc, report, fail))
}

/// `ROOT` as the script computes it: the root, absolute and resolved.
fn root_of(cx: &Context) -> PathBuf {
    cx.tracer()
        .outside(LOCATION)
        .canonicalize(cx.root())
        .unwrap_or_else(|_| cx.root().to_path_buf())
}

/// The prose population: each file's path and its text, in `git ls-files` order, a file that
/// is not UTF-8 left out as the script's `read_text` leaves it.
fn tracked(corpus: &Corpus) -> Vec<(String, String)> {
    corpus
        .entries_in(
            &["rs", "c", "h", "sh", "py", "toml", "yml", "yaml", "md"]
                .map(|end| format!("**/*.{end}")),
        )
        .filter(|(path, entry)| {
            entry.is_blob()
                && !EXCLUDED_PREFIXES.iter().any(|p| path.starts_with(p))
                && leaders(suffix(path)).is_some()
        })
        .filter_map(|(path, _)| {
            let bytes = corpus.read(path).ok().flatten()?;
            let text = std::str::from_utf8(bytes).ok()?;
            Some((path.clone(), py::universal_newlines(text)))
        })
        .collect()
}

/// A tree file's text, or the error `read_text` raises for it.
fn tree_text<'c>(corpus: &'c Corpus, rel: &str, label: &str) -> Result<&'c str, Raised> {
    match corpus.text(rel) {
        Ok(Some(text)) => Ok(text),
        Ok(None) => Err(Raised {
            class: "FileNotFoundError",
            message: format!("[Errno 2] No such file or directory: {}", py_str(label)),
        }),
        Err(e) => Err(Raised {
            class: "OSError",
            message: e.to_string(),
        }),
    }
}

fn cmd_check(cx: &Context, report: &mut Report) -> Result<u8, Raised> {
    let corpus = cx.corpus().map_err(|e| Raised {
        class: "OSError",
        message: e.to_string(),
    })?;
    let root = root_of(cx);
    let at = |rel: &str| format!("{}/{rel}", root.display());
    let mut rc = 0;

    let pin = pin_value(
        tree_text(corpus, PIN_FILE, &at(PIN_FILE))?,
        "ZENOH_C_VERSION",
    )?;
    if pin != PIN {
        report.err(format!(
            "  archive-arm FAIL: zenoh-c-oracle.pin pins zenoh-c {pin} and this\n    \
             file's arm was derived at {PIN}. Which build upstream publishes is\n    \
             a per-release fact: re-derive with `--derive --require` against a\n    \
             {pin} checkout and move PIN and ARCHIVE_ARM together."
        ));
        rc = 1;
    }

    let files = tracked(corpus);

    let mut used: BTreeSet<String> = BTreeSet::new();
    for (_, text) in &files {
        if text.contains("unstable") {
            used.extend(ARM_TOKEN_RE.findall(text));
        }
    }
    let arms: BTreeSet<String> = ARMS.iter().map(|a| a.to_string()).collect();
    if used != arms {
        for dead in arms.difference(&used) {
            report.err(format!(
                "  archive-arm FAIL: `{dead}` is in ARMS and occurs nowhere."
            ));
        }
        for extra in used.difference(&arms) {
            report.err(format!(
                "  archive-arm FAIL: the tree uses the arm id `{extra}`, which ARMS does not carry."
            ));
        }
        rc = 1;
    }

    let manifest_label = at(CAPI_C_MANIFEST);
    let manifest_text = tree_text(corpus, CAPI_C_MANIFEST, &manifest_label)?;
    let manifest_text = py::universal_newlines(manifest_text);
    let default_arm = manifest_default_arm(&manifest_label, &manifest_text)?;
    let section = features_section(&manifest_text).unwrap_or_default();
    let features_prose: Vec<&str> = py::splitlines(&section)
        .into_iter()
        .filter(|line| py::strip(line).starts_with('#'))
        .map(|line| py::strip(py::strip(line).trim_start_matches('#')))
        .collect();
    let features_prose = features_prose.join(" ");
    let named: BTreeSet<String> = ARM_ID_RE.findall(&features_prose).into_iter().collect();
    for (arm, role) in [
        (default_arm.as_str(), "its default feature set models"),
        (ARCHIVE_ARM, "upstream publishes"),
    ] {
        if !ARM_ID_RE.is_match(&features_prose) || !named.contains(arm) {
            report.err(format!(
                "  archive-arm FAIL: {CAPI_C_MANIFEST}'s [features] table does not\n    \
                 name `{arm}`, the arm {role}. This table is what a consumer\n    \
                 opens to choose a build; leaving the pairing to a reader who\n    \
                 knows to look elsewhere is what item 612 reported."
            ));
            rc = 1;
        }
    }

    let runci_label = at(RUNCI);
    let runci_text = py::universal_newlines(tree_text(corpus, RUNCI, &runci_label)?);
    let builds_label = at(BUILDS);
    let builds_text = py::universal_newlines(tree_text(corpus, BUILDS, &builds_label)?);
    let script_label = at(SCRIPT);
    let unarmed = unarmed_features(&script_label, tree_text(corpus, SCRIPT, &script_label)?)?;
    let (lattice_rc, lattice_report, lattice_fail) = check_lattice(
        (&manifest_label, &manifest_text),
        (&runci_label, &runci_text),
        (&builds_label, &builds_text),
        &unarmed,
        &|| decl_switches(corpus),
    )?;
    for line in lattice_fail {
        report.err(line);
    }
    for line in lattice_report {
        report.out(line);
    }
    if lattice_rc != 0 {
        rc = 1;
    }

    let (mentions, adjudicated, findings) = scan(&files, ARCHIVE_ARM);
    if adjudicated == 0 {
        report.err(
            "  archive-arm FAIL: no sentence in the tree states the published\n    \
             package's arm, so this gate adjudicated nothing. A population of\n    \
             zero is not a pass.",
        );
        rc = 1;
    }
    for finding in &findings {
        report.err(format!("  archive-arm FAIL: {finding}"));
        rc = 1;
    }
    report.out(format!(
        "  archive-arm: pin {PIN}; upstream publishes `{ARCHIVE_ARM}`, wz-capi-c's default models `{default_arm}`"
    ));
    report.out(format!(
        "  archive-arm: {mentions} sentence(s) name the package, {adjudicated} state its arm, {} disagree",
        findings.len()
    ));
    Ok(rc)
}

fn cmd_derive(cx: &Context, report: &mut Report, require: bool, dir: &str, prefix: &str) -> u8 {
    let mut rc = 0;
    let mut reached = 0;
    let dir_path = PathBuf::from(dir);
    let checkout = cx.tracer().outside(CHECKOUT);
    let upstream = match derive_from_upstream(checkout, &dir_path) {
        Ok(arm) => Some(arm),
        Err(exc) => {
            if require {
                report.err(format!(
                    "  archive-arm FAIL \u{2014} required, and upstream's workflow could not\n    \
                     be read: {}",
                    exc.message
                ));
                rc = 1;
            } else {
                report.out(format!(
                    "  archive-arm SKIP \u{2014} no zenoh-c source checkout at {dir} ({})",
                    exc.message
                ));
            }
            None
        }
    };
    if let Some(upstream) = upstream {
        reached += 1;
        match checkout_version(checkout, &dir_path) {
            Err(exc) => {
                report.err(format!(
                    "  archive-arm FAIL: {dir} is a zenoh-c checkout whose version\n    \
                     cannot be read ({}), so which upstream this derivation\n    \
                     read is unknown. A check that cannot read its input must not\n    \
                     report green.",
                    exc.message
                ));
                rc = 1;
            }
            Ok(seen) => {
                report.out(format!(
                    "  archive-arm: the checkout at {dir} is zenoh-c {seen}"
                ));
                if let Some(stale) = grade_checkout_version(&seen, dir) {
                    report.err(stale);
                    rc = 1;
                }
            }
        }
        report.out(format!(
            "  archive-arm: upstream's release workflow builds the package `{upstream}`"
        ));
        if upstream != ARCHIVE_ARM {
            report.err(format!(
                "  archive-arm FAIL: this file says `{ARCHIVE_ARM}` and upstream's\n    \
                 own release workflow says `{upstream}`. Upstream is the fact;\n    \
                 move ARCHIVE_ARM and re-run `--check` for the sentences."
            ));
            rc = 1;
        }
    }
    let installed = match derive_from_install(cx.tracer(), &root_of(cx), prefix) {
        Ok(arm) => Some(arm),
        Err(exc) => {
            if require {
                report.err(format!(
                    "  archive-arm FAIL \u{2014} required, and no oracle is installed at\n    \
                     {prefix}: {}",
                    exc.message
                ));
                rc = 1;
            } else {
                report.out(format!(
                    "  archive-arm SKIP \u{2014} no installed oracle at {prefix}"
                ));
            }
            None
        }
    };
    if let Some(installed) = installed {
        reached += 1;
        report.out(format!(
            "  archive-arm: the oracle installed at {prefix} is `{installed}`"
        ));
        if installed != ARCHIVE_ARM {
            report.err(format!(
                "  archive-arm FAIL: the oracle at {prefix} is `{installed}` and\n    \
                 the published package is `{ARCHIVE_ARM}`. Either that prefix\n    \
                 holds a source build rather than the package, or the package\n    \
                 moved; the lanes that compare wz against it assume the latter."
            ));
            rc = 1;
        }
    }
    if require && reached == 0 {
        report.err("  archive-arm FAIL \u{2014} required and NEITHER derivation ran.");
        rc = 1;
    }
    rc
}

// ── the selftest's fixtures ─────────────────────────────────────────────────

type Cases = Vec<(String, bool)>;

fn case(cases: &mut Cases, name: impl Into<String>, ok: bool) {
    cases.push((name.into(), ok));
}

fn scan_one(path: &str, text: &str, arm: &str) -> (usize, usize, Vec<String>) {
    scan(&[(path.to_string(), text.to_string())], arm)
}

/// The prose fixtures: each a shape a per-line or phrase-list reading lets through.
fn prose_cases() -> Cases {
    let mut cases = Cases::new();
    let (_, adj, findings) = scan_one(
        "wrapped.rs",
        "//! The published standalone archive is the\n//! no-unstable build.\nfn main() {}\n",
        "unstable-shm",
    );
    case(&mut cases, "a wrapped stale claim is adjudicated", adj == 1);
    case(
        &mut cases,
        "a wrapped stale claim is a finding",
        findings.len() == 1,
    );
    let (_, adj, findings) = scan_one(
        "good.rs",
        "//! The published archive is the `unstable-shm` build.\n",
        "unstable-shm",
    );
    case(
        &mut cases,
        "the canonical form passes",
        adj == 1 && findings.is_empty(),
    );
    let (_, adj, findings) = scan_one(
        "both.sh",
        "# The published archive (`nounstable`) and the CI build\n# (`unstable-shm`) are different oracles.\n",
        "unstable-shm",
    );
    case(
        &mut cases,
        "the nearer arm id is the one judged",
        adj == 1 && findings.len() == 1,
    );
    let (_, adj, findings) = scan_one(
        "contrast.rs",
        "//! That archive resolves as `unstable-shm`, so building from\n//! source is the only route to a `nounstable` oracle now.\n",
        "unstable-shm",
    );
    case(
        &mut cases,
        "a correct contrast passes",
        adj == 1 && findings.is_empty(),
    );
    let (_, adj, findings) = scan_one(
        "refute.md",
        "The published archive is the `unstable-shm` build at every release measured, and was never `nounstable`.\n",
        "unstable-shm",
    );
    case(
        &mut cases,
        "a refutation passes",
        adj == 1 && findings.is_empty(),
    );
    let (_, adj, findings) = scan_one(
        "macro.md",
        "The published archive is the `nounstable` build, carrying `Z_FEATURE_UNSTABLE_API`.\n",
        "nounstable",
    );
    case(
        &mut cases,
        "a macro the arm lacks is a finding",
        adj == 1 && findings.len() == 1,
    );
    let (_, adj, findings) = scan_one(
        "dated.sh",
        "# At 1.5.0 the published archive was the `nounstable` build.\n",
        "unstable-shm",
    );
    case(
        &mut cases,
        "dating a stale claim does not excuse it",
        adj == 1 && findings.len() == 1,
    );
    let (mentions, adj, _) = scan_one(
        "mention.sh",
        "# Fetch the release archive and unpack it.\n",
        "unstable-shm",
    );
    case(
        &mut cases,
        "a bare mention is not adjudicated",
        mentions == 1 && adj == 0,
    );
    let (_, adj, findings) = scan_one(
        "code.yml",
        "# The published archive is the `unstable-shm` build.\n  key: zenoh-c-shm-cache\n# It is fetched once.\n",
        "unstable-shm",
    );
    case(
        &mut cases,
        "code does not join prose",
        adj == 1 && findings.is_empty(),
    );
    cases
}

/// The manifest reader walks the feature closure, not the literal list.
fn manifest_cases() -> Cases {
    let mut cases = Cases::new();
    let closure = manifest_default_arm(
        "Cargo.toml",
        "[features]\ndefault = [\"archive-arm\"]\narchive-arm = [\"zenoh-c-shared-memory\"]\n\
         zenoh-c-no-unstable-api = []\nzenoh-c-shared-memory = []\n\n[dependencies]\n",
    );
    case(
        &mut cases,
        "the default arm follows the feature closure",
        closure.as_deref() == Ok("unstable-shm"),
    );
    let bare = manifest_default_arm(
        "Cargo.toml",
        "[features]\nzenoh-c-no-unstable-api = []\nzenoh-c-shared-memory = []\n\n[dependencies]\n",
    );
    case(
        &mut cases,
        "an absent default is the bare arm",
        bare.as_deref() == Ok("unstable"),
    );
    cases
}

/// The arm-id tokeniser, the axis inversion and the sentence splitter.
fn vocabulary_cases() -> Cases {
    let mut cases = Cases::new();
    let ids = |text: &str| -> BTreeSet<String> { ARM_ID_RE.findall(text).into_iter().collect() };
    case(
        &mut cases,
        "`no-unstable` is not an arm id",
        ids("the no-unstable build").is_empty(),
    );
    case(
        &mut cases,
        "a bare adjective is not an arm id",
        ids("built without unstable").is_empty(),
    );
    case(
        &mut cases,
        "`unstable-shm` reads whole",
        ids("the `unstable-shm` build") == BTreeSet::from(["unstable-shm".to_string()]),
    );
    case(
        &mut cases,
        "arm_axes inverts arm_id",
        ARMS.iter().all(|n| {
            let axes = axes_of(n);
            arm_id(axes.unstable, axes.shm) == *n
        }),
    );
    case(
        &mut cases,
        "a filename is not a sentence end",
        sentences("Run install-zenoh-c.sh first. Then build.").len() == 2,
    );
    case(
        &mut cases,
        "a version is not a sentence end",
        sentences("The pin is 1.10.0 today.").len() == 1,
    );
    cases
}

/// The checkout's version: the reader over real files, the decision over the pin.
fn checkout_cases(tracer: &Tracer) -> Cases {
    let mut cases = Cases::new();
    let fixture = tracer.outside(FIXTURES);
    let tmp = match wz_corpus::scratch::TempDir::new("zenoh-c-archive-arm") {
        Ok(tmp) => tmp,
        Err(e) => {
            case(&mut cases, format!("a temporary directory: {e}"), false);
            return cases;
        }
    };
    let ck = tmp.path.join("checkout");
    let made = std::fs::create_dir(&ck)
        .and_then(|()| std::fs::write(ck.join("version.txt"), format!("{PIN}\n")));
    case(
        &mut cases,
        "a checkout states its version",
        made.is_ok() && checkout_version(fixture, &ck).as_deref() == Ok(PIN),
    );
    let shown = ck.to_string_lossy().to_string();
    case(
        &mut cases,
        "the pin passes",
        grade_checkout_version(PIN, &shown).is_none(),
    );
    let older = match PIN.rsplit_once('.') {
        Some((head, last)) if last != "0" => format!("{head}.0"),
        _ => format!("{PIN}.0"),
    };
    let stale = grade_checkout_version(&older, &shown);
    case(
        &mut cases,
        "a checkout that is not the pin reds",
        stale
            .as_deref()
            .is_some_and(|m| m.contains(&older) && m.contains(PIN)),
    );
    let _ = std::fs::write(ck.join("version.txt"), "   \n");
    case(
        &mut cases,
        "an empty version.txt raises",
        matches!(
            checkout_version(fixture, &ck),
            Err(Raised {
                class: "ValueError",
                ..
            })
        ),
    );
    let _ = std::fs::remove_file(ck.join("version.txt"));
    case(
        &mut cases,
        "an absent version.txt raises",
        matches!(
            checkout_version(fixture, &ck),
            Err(Raised {
                class: "FileNotFoundError" | "PermissionError" | "OSError",
                ..
            })
        ),
    );
    cases
}

const GOOD_MANIFEST: &str =
    "[features]\nzenoh-c-no-unstable-api = []\nzenoh-c-shared-memory = []\n\n[dependencies]\n";
const GOOD_BUILDS: &str = concat!(
    "wz_capi_c_over_default() {\n",
    "    a=\"$(python3 scripts/lib/wz_config.py --drop-in-features c \"$h\")\"\n",
    "    echo \"$a\"\n",
    "}\n",
    "wz_capi_c_oracle_words() {\n",
    "    echo \"--features $(wz_capi_c_over_default)\"\n",
    "}\n",
);
const GOOD_RUNCI: &str = concat!(
    "layer_c1cc() {\n",
    "    cargo test -p wz-capi-c --quiet\n",
    "    cargo test -p wz-capi-c --features zenoh-c-shared-memory --quiet\n",
    "}\n",
);
const SHM_LEG: &str = "    cargo test -p wz-capi-c --features zenoh-c-shared-memory --quiet\n";

/// The declaration's two arm rows, as `deploy/wz-config.toml` writes them.
fn good_decl() -> Vec<Switch> {
    vec![
        Switch {
            original: Some("zenoh-c".into()),
            macro_name: Some("Z_FEATURE_UNSTABLE_API".into()),
            sense: Some("inverse".into()),
            anchor: "wz-capi-c/zenoh-c-no-unstable-api".into(),
        },
        Switch {
            original: Some("zenoh-c".into()),
            macro_name: Some("Z_FEATURE_SHARED_MEMORY".into()),
            sense: None,
            anchor: "wz-capi-c/zenoh-c-shared-memory".into(),
        },
    ]
}

/// The fixture's features that select no arm: the one engine, as the script's `ENGINE_FEATURES`.
fn fixture_unarmed() -> BTreeSet<String> {
    ["os-host"].map(str::to_string).into()
}

fn lattice(manifest: &str, runci: &str, decl: Vec<Switch>) -> (u8, String) {
    lattice_over(manifest, runci, GOOD_BUILDS, decl)
}

fn lattice_over(manifest: &str, runci: &str, builds: &str, decl: Vec<Switch>) -> (u8, String) {
    match check_lattice(
        ("lat.toml", manifest),
        ("lat.sh", runci),
        ("lat-builds.sh", builds),
        &fixture_unarmed(),
        &|| Ok(decl.clone()),
    ) {
        Ok((code, _, failures)) => (code, failures.join("\n")),
        Err(raised) => (2, raised.line()),
    }
}

/// The arm lattice, driven through the function `--check` calls over mutated copies of the two
/// files it reads.
fn lattice_cases() -> Cases {
    let mut cases = Cases::new();
    let (rc, _) = lattice(GOOD_MANIFEST, GOOD_RUNCI, good_decl());
    case(&mut cases, "the shipped shape passes", rc == 0);
    let (rc, why) = lattice(
        &GOOD_MANIFEST.replacen(
            "[features]\n",
            "[features]\ndefault = [\"zenoh-c-shared-memory\"]\n",
            1,
        ),
        GOOD_RUNCI,
        good_decl(),
    );
    case(
        &mut cases,
        "a default off the origin loses two arms",
        rc == 1
            && why.contains("out of ADDITIVE reach")
            && why.contains("`nounstable`")
            && why.contains("`unstable`"),
    );
    let (rc, why) = lattice(
        &GOOD_MANIFEST.replace(
            "\n[dependencies]",
            "zenoh-c-something-else = []\n\n[dependencies]",
        ),
        GOOD_RUNCI,
        good_decl(),
    );
    case(
        &mut cases,
        "an unclassified feature is refused",
        rc == 1 && why.contains("does not classify"),
    );
    // Red if the engine is left out of the classification: an engine selects no arm, so a
    // manifest that declares it passes, and one that declares an engine it does not know is
    // refused.
    let (rc, _) = lattice(
        &GOOD_MANIFEST.replace("\n[dependencies]", "os-host = []\n\n[dependencies]"),
        GOOD_RUNCI,
        good_decl(),
    );
    case(
        &mut cases,
        "the engine feature is classified, no arm",
        rc == 0,
    );
    let (rc, why) = lattice(
        &GOOD_MANIFEST.replace("\n[dependencies]", "engine-tokio = []\n\n[dependencies]"),
        GOOD_RUNCI,
        good_decl(),
    );
    case(
        &mut cases,
        "an engine the crate does not have is refused",
        rc == 1 && why.contains("`engine-tokio`") && why.contains("does not classify"),
    );
    let (rc, why) = lattice(GOOD_MANIFEST, &GOOD_RUNCI.replace(SHM_LEG, ""), good_decl());
    case(
        &mut cases,
        "an unpriced divergence is refused",
        rc == 1 && why.contains("no `cargo test -p wz-capi-c` leg"),
    );
    let (rc, why) = lattice(
        GOOD_MANIFEST,
        &GOOD_RUNCI.replace(
            SHM_LEG,
            "    # cargo test -p wz-capi-c --features zenoh-c-shared-memory\n",
        ),
        good_decl(),
    );
    case(
        &mut cases,
        "a COMMENTED-OUT leg does not pay the divergence",
        rc == 1 && why.contains("no `cargo test -p wz-capi-c` leg"),
    );
    let (rc, why) = lattice(GOOD_MANIFEST, GOOD_RUNCI, good_decl()[..1].to_vec());
    case(
        &mut cases,
        "a rule blind to an axis is refused",
        rc == 1 && why.contains("never adds") && why.contains("zenoh-c-shared-memory"),
    );
    let mut inverted = good_decl();
    inverted[0].sense = None;
    let (rc, why) = lattice(GOOD_MANIFEST, GOOD_RUNCI, inverted);
    case(
        &mut cases,
        "a rule reading an inverse axis the other way round is refused",
        rc == 1 && why.contains("serves an oracle on"),
    );
    let (rc, why) = lattice_over(
        GOOD_MANIFEST,
        GOOD_RUNCI,
        &GOOD_BUILDS.replace(
            "echo \"--features",
            "echo \"--no-default-features --features",
        ),
        good_decl(),
    );
    case(
        &mut cases,
        "selecting an arm by subtraction is refused",
        rc == 1 && why.contains("SUBTRACTION"),
    );
    let (rc, why) = lattice_over(
        GOOD_MANIFEST,
        GOOD_RUNCI,
        &GOOD_BUILDS.replace("--drop-in-features c", "--features pico"),
        good_decl(),
    );
    case(
        &mut cases,
        "a selector that does not call the declaration's rule is refused",
        rc == 1 && why.contains("does not call"),
    );
    let (rc, why) = lattice_over(
        GOOD_MANIFEST,
        GOOD_RUNCI,
        &GOOD_BUILDS.replace("wz_capi_c_over_default() {", "_some_other_name() {"),
        good_decl(),
    );
    case(
        &mut cases,
        "a selector this gate cannot find is not a pass",
        rc == 1 && why.contains("no function"),
    );
    let (rc, why) = lattice_over(
        GOOD_MANIFEST,
        GOOD_RUNCI,
        &GOOD_BUILDS.replace("wz_capi_c_oracle_words() {", "_some_other_name() {"),
        good_decl(),
    );
    case(
        &mut cases,
        "a words function this gate cannot find is not a pass",
        rc == 1 && why.contains("no function"),
    );
    let checkout = Path::new("/c");
    let at = |named: Option<&str>, root: Option<&str>, rel: &str| {
        oracle_location(named, root, checkout, rel).map_err(|raised| raised.line())
    };
    case(
        &mut cases,
        "a named prefix and source are read where they are named",
        at(Some("/p"), None, PREFIX_TREE) == Ok("/p".to_string())
            && at(Some("/r"), None, REF_TREE) == Ok("/r".to_string()),
    );
    case(
        &mut cases,
        "an unnamed prefix and source are the zenoh-c fixture's tree paths",
        at(None, None, PREFIX_TREE) == Ok("/c/target/zenoh-c".to_string())
            && at(Some(""), None, REF_TREE) == Ok("/c/target/zenoh-c-ref".to_string()),
    );
    case(
        &mut cases,
        "the fixture's tree paths move with the artifact root",
        at(None, Some("/a"), PREFIX_TREE) == Ok("/a/target/zenoh-c".to_string())
            && at(None, Some("/a"), REF_TREE) == Ok("/a/target/zenoh-c-ref".to_string()),
    );
    case(
        &mut cases,
        "arm_features round-trips through arm_of",
        ARMS.iter().all(|a| arm_of(&arm_features(a)) == *a),
    );
    case(
        &mut cases,
        "the shipped default is the origin",
        arm_features("unstable").is_empty(),
    );
    cases
}

/// The pin file's reader: a comment naming the key is not the key, an absent or empty key
/// raises.
fn pin_cases() -> Cases {
    let mut cases = Cases::new();
    let text = "# ZENOH_C_VERSION=0.0.0\nZENOH_C_VERSION=9.9.9\nOTHER=x\n";
    case(
        &mut cases,
        "the pin is the KEY= line, not a comment naming it",
        pin_value(text, "ZENOH_C_VERSION").as_deref() == Ok("9.9.9"),
    );
    for (label, text) in [("absent", "OTHER=x\n"), ("empty", "ZENOH_C_VERSION=\n")] {
        case(
            &mut cases,
            format!("a {label} pin key is refused"),
            pin_value(text, "ZENOH_C_VERSION").is_err(),
        );
    }
    cases
}

/// The shipped pin file: every key its readers use, every digest a lowercase SHA-256.
fn tree_pin_cases(pin_text: &str) -> Result<Cases, Raised> {
    let mut cases = Cases::new();
    let mut every = true;
    for key in [
        "ZENOH_C_VERSION",
        "ZENOH_C_ARCHIVE",
        "ZENOH_C_RELEASE_URL",
        "ZENOH_C_SOURCE_URL",
        "ZENOH_C_SOURCE_SHA256",
        "ZENOH_C_SHA256_x86_64-unknown-linux-gnu",
        "ZENOH_C_SHA256_aarch64-unknown-linux-gnu",
    ] {
        if pin_value(pin_text, key)?.is_empty() {
            every = false;
            break;
        }
    }
    case(
        &mut cases,
        "the shipped pin file names every key its readers use",
        every,
    );
    let digests: Vec<&str> = py::splitlines(pin_text)
        .into_iter()
        .filter(|line| {
            line.starts_with("ZENOH_C_SHA256_") || line.starts_with("ZENOH_C_SOURCE_SHA256=")
        })
        .map(|line| line.split_once('=').map_or("", |(_, v)| v))
        .collect();
    case(
        &mut cases,
        "every pinned digest is a SHA-256 in lowercase hex",
        !digests.is_empty() && digests.iter().all(|d| DIGEST_RE.fullmatch(d).is_some()),
    );
    Ok(cases)
}

fn cmd_selftest(cx: &Context, report: &mut Report) -> Result<u8, Raised> {
    let mut cases = Cases::new();
    cases.extend(prose_cases());
    cases.extend(manifest_cases());
    cases.extend(vocabulary_cases());
    cases.extend(checkout_cases(cx.tracer()));
    cases.extend(lattice_cases());
    cases.extend(pin_cases());
    let corpus = cx.corpus().map_err(|e| Raised {
        class: "OSError",
        message: e.to_string(),
    })?;
    let label = format!("{}/{PIN_FILE}", root_of(cx).display());
    let pin_text = py::universal_newlines(tree_text(corpus, PIN_FILE, &label)?);
    let tail = tree_pin_cases(&pin_text);
    let failed_before = |cases: &Cases, report: &mut Report| {
        for (name, ok) in cases {
            if !ok {
                report.err(format!("  archive-arm selftest FAIL: {name}"));
            }
        }
    };
    match tail {
        Ok(more) => cases.extend(more),
        Err(raised) => {
            failed_before(&cases, report);
            return Err(raised);
        }
    }
    failed_before(&cases, report);
    let passed = cases.iter().filter(|(_, ok)| *ok).count();
    report.out(format!(
        "  archive-arm selftest: {passed}/{} arm(s) pass",
        cases.len()
    ));
    Ok(u8::from(passed != cases.len()))
}

// ── the command line ────────────────────────────────────────────────────────

const CLI: Cli = Cli::new(&[
    Arg::flag(&["--arm"], "arm").help("print the published package's arm id and exit"),
    Arg::flag(&["--check"], "check")
        .help("adjudicate the tree's sentences (needs no external input)"),
    Arg::flag(&["--derive"], "derive")
        .help("re-derive the fact from upstream and from the install"),
    Arg::flag(&["--require"], "require")
        .help("with --derive, an absent input is a FAIL rather than a SKIP"),
    Arg::flag(&["--selftest"], "selftest"),
    Arg::value(&["--ref"], "ref")
        .help("zenoh-c source checkout (default $WZ_ZENOH_C_REF or the zenoh-c fixture's)"),
    Arg::value(&["--prefix"], "prefix")
        .help("install prefix (default $WZ_ZENOH_C_PREFIX or the zenoh-c fixture's)"),
])
.description("the published zenoh-c package's arm");

/// A report that ends where the script dies on an exception it does not catch.
fn died(mut report: Report, raised: &Raised) -> Report {
    report.err(raised.line());
    report.code = 1;
    report
}

/// `Path(args.<x>) if args.<x> else oracle_*()`, as `str(Path(...))`: the location given, else
/// the one `var` names, else the tree path `rel` the `zenoh-c` test fixture is linked at, under
/// the artifact root when one is set (scripts/lib/fixtures.toml).
fn located(
    tracer: &Tracer,
    checkout: &Path,
    given: Option<&str>,
    var: &str,
    rel: &str,
) -> Result<String, Raised> {
    if let Some(given) = given.filter(|g| !g.is_empty()) {
        return Ok(pathlib_str(given));
    }
    let named = tracer.var_os(var).map(|v| v.to_string_lossy().into_owned());
    let root = artifact_root::env_value(tracer);
    oracle_location(named.as_deref(), root.as_deref(), checkout, rel)
}

/// `oracle_prefix` and `oracle_source`: the location `named` names, else the tree path `rel`
/// under the artifact root `root` (the checkout when unset); an empty value names nothing, as the
/// shell's `${VAR:-}` reads it.
fn oracle_location(
    named: Option<&str>,
    root: Option<&str>,
    checkout: &Path,
    rel: &str,
) -> Result<String, Raised> {
    if let Some(named) = named.filter(|n| !n.is_empty()) {
        return Ok(pathlib_str(named));
    }
    artifact_root::artifact(rel, root, checkout)
        .map(|at| pathlib_str(&at.to_string_lossy()))
        .map_err(Raised::value)
}

/// The gate.
pub struct ZenohCArchiveArm;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &ZenohCArchiveArm;

impl Gate for ZenohCArchiveArm {
    fn origin(&self) -> Origin {
        Origin::Script("scripts/lib/zenoh_c_archive_arm.py")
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

    /// The archive arm the zenoh-c oracle lane derives and requires.
    #[cfg(test)]
    fn lane_forms(&self) -> &'static [&'static [&'static str]] {
        &[&["--derive", "--require"]]
    }

    /// The zenoh-c oracle and its source tree, which the lane makes present before it derives the
    /// arm (`_c1cc_zenoh_c_oracle`), each held to the pin's SHA-256.
    #[cfg(test)]
    fn fixtures(&self) -> &'static [&'static str] {
        &["zenoh-c"]
    }

    fn check(&self, cx: &Context) -> Report {
        let mut report = Report::default();
        match cmd_check(cx, &mut report) {
            Ok(code) => {
                report.code = code;
                report
            }
            Err(raised) => died(report, &raised),
        }
    }

    fn selftest(&self, cx: &Context) -> Report {
        let mut report = Report::default();
        match cmd_selftest(cx, &mut report) {
            Ok(code) => {
                report.code = code;
                report
            }
            Err(raised) => died(report, &raised),
        }
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let prog = prog(self);
        let args = match CLI.parse(prog, argv) {
            Ok(args) => args,
            Err(stop) => return stop.into(),
        };
        let (arm, check, derive, selftest) = (
            args.flag("arm"),
            args.flag("check"),
            args.flag("derive"),
            args.flag("selftest"),
        );
        if !(arm || check || derive || selftest) {
            return CLI
                .error(
                    prog,
                    "one of --arm / --check / --derive / --selftest is required",
                )
                .into();
        }
        let mut report = Report::default();
        let mut rc = 0;
        if arm {
            report.out(ARCHIVE_ARM);
        }
        if selftest {
            match cmd_selftest(cx, &mut report) {
                Ok(code) => rc |= code,
                Err(raised) => return died(report, &raised),
            }
        }
        if check {
            match cmd_check(cx, &mut report) {
                Ok(code) => rc |= code,
                Err(raised) => return died(report, &raised),
            }
        }
        if derive {
            let tracer = cx.tracer();
            let checkout = root_of(cx);
            let dir = located(
                tracer,
                &checkout,
                args.value("ref"),
                "WZ_ZENOH_C_REF",
                REF_TREE,
            );
            let prefix = located(
                tracer,
                &checkout,
                args.value("prefix"),
                "WZ_ZENOH_C_PREFIX",
                PREFIX_TREE,
            );
            match (dir, prefix) {
                (Ok(dir), Ok(prefix)) => {
                    rc |= cmd_derive(cx, &mut report, args.flag("require"), &dir, &prefix);
                }
                (Err(raised), _) | (_, Err(raised)) => return died(report, &raised),
            }
        }
        report.code = rc;
        report
    }

    fn cli(&self) -> Cli {
        CLI
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "zenoh_c_archive_arm");
    }

    fn all_pass(cases: Cases) {
        let failed: Vec<&str> = cases
            .iter()
            .filter(|(_, ok)| !ok)
            .map(|(name, _)| name.as_str())
            .collect();
        assert!(failed.is_empty(), "failed: {failed:?}");
    }

    #[test]
    fn prose_claims_are_adjudicated_by_the_arm_nearest_the_package() {
        all_pass(prose_cases());
    }

    #[test]
    fn the_manifest_default_follows_the_feature_closure() {
        all_pass(manifest_cases());
    }

    #[test]
    fn arm_ids_axes_and_sentences_read_as_the_script_reads_them() {
        all_pass(vocabulary_cases());
    }

    #[test]
    fn a_checkout_states_its_version_and_one_off_the_pin_reds() {
        all_pass(checkout_cases(&Tracer::default()));
    }

    #[test]
    fn the_arm_lattice_refuses_every_mutation_of_its_two_inputs() {
        all_pass(lattice_cases());
    }

    #[test]
    fn the_pin_file_reader_takes_the_key_line_and_refuses_an_absent_or_empty_key() {
        all_pass(pin_cases());
    }

    #[test]
    fn a_shipped_pin_file_names_every_key_and_lowercase_digests() {
        let digest = "a".repeat(64);
        let text = format!(
            "ZENOH_C_VERSION=1\nZENOH_C_ARCHIVE=a\nZENOH_C_RELEASE_URL=u\nZENOH_C_SOURCE_URL=s\n\
             ZENOH_C_SOURCE_SHA256={digest}\nZENOH_C_SHA256_x86_64-unknown-linux-gnu={digest}\n\
             ZENOH_C_SHA256_aarch64-unknown-linux-gnu={digest}\n"
        );
        all_pass(tree_pin_cases(&text).unwrap());
        let upper = text.replace(&digest, &"A".repeat(64));
        let cases = tree_pin_cases(&upper).unwrap();
        assert_eq!(cases.iter().filter(|(_, ok)| !ok).count(), 1);
        assert!(tree_pin_cases("ZENOH_C_VERSION=1\n").is_err());
    }

    #[test]
    fn a_finding_names_the_file_the_fault_and_the_sentence() {
        let (mentions, adjudicated, findings) = scan_one(
            "docs/x.md",
            "The published archive is the `nounstable` build.\n",
            "unstable-shm",
        );
        assert_eq!((mentions, adjudicated), (1, 1));
        assert_eq!(
            findings,
            ["docs/x.md: puts the `nounstable` arm next to the package, not `unstable-shm`\n      \
              The published archive is the `nounstable` build."]
        );
        let (_, _, unnamed) = scan_one("a.sh", "# The archive is the shm build.\n", "unstable-shm");
        assert_eq!(
            unnamed,
            ["a.sh: states the arm without naming `unstable-shm`\n      The archive is the shm build."]
        );
        assert_eq!(
            scan_one("a.txt", "The archive is `nounstable`.\n", "unstable-shm").0,
            0
        );
    }

    #[test]
    fn the_lattice_reports_its_population() {
        let (rc, report, failures) = check_lattice(
            ("m", GOOD_MANIFEST),
            ("r", GOOD_RUNCI),
            ("b", GOOD_BUILDS),
            &fixture_unarmed(),
            &|| Ok(good_decl()),
        )
        .unwrap();
        assert_eq!((rc, failures.len()), (0, 0));
        assert_eq!(
            report,
            ["  archive-arm: 4 arm(s) from 2 axis(es), all additively reachable from the default \
              []; divergence ['zenoh-c-shared-memory'] run by 1 of 2 wz-capi-c test leg(s)"]
        );
        let raised = check_lattice(
            ("m", "[package]\n"),
            ("r", GOOD_RUNCI),
            ("b", GOOD_BUILDS),
            &fixture_unarmed(),
            &|| Ok(good_decl()),
        )
        .unwrap_err();
        assert_eq!(raised.line(), "ValueError: m: no [features] table");
    }

    #[test]
    fn the_command_line_is_the_scripts_argparse() {
        const USAGE: &str = "usage: zenoh_c_archive_arm.py [-h] [--arm] [--check] [--derive] [--require]\n                              [--selftest] [--ref REF] [--prefix PREFIX]\n";
        const HELP: &str = concat!(
            "usage: zenoh_c_archive_arm.py [-h] [--arm] [--check] [--derive] [--require]\n",
            "                              [--selftest] [--ref REF] [--prefix PREFIX]\n",
            "\n",
            "the published zenoh-c package's arm\n",
            "\n",
            "options:\n",
            "  -h, --help       show this help message and exit\n",
            "  --arm            print the published package's arm id and exit\n",
            "  --check          adjudicate the tree's sentences (needs no external input)\n",
            "  --derive         re-derive the fact from upstream and from the install\n",
            "  --require        with --derive, an absent input is a FAIL rather than a SKIP\n",
            "  --selftest\n",
            "  --ref REF        zenoh-c source checkout (default $WZ_ZENOH_C_REF or the\n",
            "                   zenoh-c fixture's)\n",
            "  --prefix PREFIX  install prefix (default $WZ_ZENOH_C_PREFIX or the zenoh-c\n",
            "                   fixture's)\n",
        );
        let cx = Context::new(PathBuf::from("/nonexistent"));
        let run = |argv: &[&str]| {
            let argv: Vec<String> = argv.iter().map(|a| a.to_string()).collect();
            ZenohCArchiveArm.main(&cx, &argv)
        };
        let arm = run(&["--arm"]);
        assert_eq!((arm.code, arm.stdout.as_str()), (0, "unstable-shm\n"));
        let none = run(&[]);
        assert_eq!(none.code, 2);
        assert!(none.stderr.ends_with(
            "zenoh_c_archive_arm.py: error: one of --arm / --check / --derive / --selftest is required\n"
        ));
        assert!(none.stderr.starts_with(USAGE));
        let help = run(&["--arm", "-h"]);
        assert_eq!((help.code, help.stdout.as_str()), (0, HELP));
        let ambiguous = run(&["--re"]);
        assert!(ambiguous
            .stderr
            .ends_with("error: ambiguous option: --re could match --require, --ref\n"));
        let missing = run(&["--ref"]);
        assert!(missing
            .stderr
            .ends_with("error: argument --ref: expected one argument\n"));
        let explicit = run(&["--arm=1"]);
        assert!(explicit
            .stderr
            .ends_with("error: argument --arm: ignored explicit argument '1'\n"));
        let unknown = run(&["--arm", "x", "--bogus"]);
        assert!(unknown
            .stderr
            .ends_with("error: unrecognized arguments: x --bogus\n"));
        let abbreviated = run(&["--ar"]);
        assert_eq!(abbreviated.stdout, "unstable-shm\n");
    }

    #[test]
    fn a_path_prints_as_pathlib_prints_it() {
        assert_eq!(pathlib_str("/a//b/./c/"), "/a/b/c");
        assert_eq!(pathlib_str("a/../b"), "a/../b");
        assert_eq!(pathlib_str(""), ".");
        assert_eq!(suffix("a/b.rs"), ".rs");
        assert_eq!(suffix("a/.bashrc"), "");
        assert_eq!(suffix("a/b."), "");
    }
}
