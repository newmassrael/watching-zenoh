// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `layer-direction`: the server layer sits above the session engine, never below it, and the
//! extension doors of the pico C ABI reach its core only as a library of their own could.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! layer_direction_gate`. It is the port of the script of the same name, whose output it gave byte
//! for byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! The server layer sits above the session engine, never below it, and the extension doors of the
//! pico C ABI reach its core only as a library of their own could. A server-layer module
//! (`storage_*`, `admin*`, `extauth_*`) in `crates/wz-session-core/src` is a finding; the core, and
//! every crate the server layer is built on, names none of the server-layer crates (`wz-storage`,
//! `wz-admin`, `wz-auth`, `wz-app-frame`, `wz-app-schema`) as a dependency or by path in its
//! source; the fuzz workspace (`crates/wz-fuzz`) stands on the product's crates and no manifest of
//! theirs names a path of it; and the tables the rules read are held to the tree in both directions.
//!
//! # Differences from the script
//!
//! 1. Comments and literal bodies are blanked by the language's lexer (`SourceFile::stripped`),
//!    not by `rust_comments.strip_comments`. Lines agree.
//! 2. The population is the corpus's: a module, a door or a Rust file is a tracked file, and a
//!    directory is one that holds a tracked file. The Python lists the disk, so an untracked file
//!    under a crate's `src` (or an empty directory there) is read by it only.
//! 3. A package whose manifest lies outside the tree has no files here, so its `src` is "no source
//!    directory"; the Python reads it from the disk.
//! 4. A file that is not UTF-8 is read with its invalid bytes replaced; the Python dies on it with
//!    a traceback, as it does on metadata that is not JSON, which is refused here with one line.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;
use std::sync::LazyLock;

use serde_json::Value;
use wz_corpus::py::{normpath, rstrip, splitlines, strip};
use wz_corpus::pyre::{self, Re};
use wz_corpus::trace::LOCATION;
use wz_corpus::{Corpus, Literals, SourceFile};

use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::pylib::cargo_workspaces;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: true,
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

const CORE: &str = "wz-session-core";

/// Each upper crate's package name and the identifier its library is named by.
const UPPER: [(&str, &str); 3] = [
    ("wz-auth", "wz_auth"),
    ("wz-storage", "wz_storage"),
    ("wz-admin", "wz_admin"),
];

/// Every crate built on the core and never named by it, in the script's order.
const ABOVE_CORE: [(&str, &str); 5] = [
    UPPER[0],
    UPPER[1],
    UPPER[2],
    ("wz-app-frame", "wz_app_frame"),
    ("wz-app-schema", "wz_app_schema"),
];

/// The crates below the core (rule 9) and the workspace members each may depend on. None of them can
/// name the core, so none holds state of it: an extension door links any of them for itself
/// ([`below_core`]), where a member a row allows and that has no row of its own is the core's.
const BELOW_CORE: [(&str, &[&str]); 3] = [
    ("wz-platform", &["wz-host-sync"]),
    // The one body of every global heap block: built on the allocator trait, on the ownership
    // kernel whose counts its shared values are kept by, and on the model checker's atomics where its
    // tests search a shared free list's orders (`model`).
    ("wz-heap", &["wz-host-sync", "wz-own", "wz-runtime-core"]),
    // The ownership kernel: built on no member.
    ("wz-own", &[]),
];

/// Whether `ident` is the library of a crate of [`BELOW_CORE`].
fn below_core(ident: &str) -> bool {
    BELOW_CORE
        .iter()
        .any(|(name, _)| name.replace('-', "_") == ident)
}

/// The members a crate below the core may use in its tests alone: the host's test fixtures, and
/// what ends a test process where a thread that is no test's panics. They name no member of the
/// workspace but each other ([`grade`] holds them to it).
const TEST_FIXTURES: [&str; 2] = ["wz-host-test-support", "wz-test-panics"];

/// The fuzz workspace, by its directory beside the crates: every target of it is built on the
/// product, on a toolchain of its own.
const FUZZ: &str = "wz-fuzz";

/// The server modules not yet moved: a ratchet, empty since the last one moved.
const IN_CORE: [&str; 0] = [];

static SERVER_STEM: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^(?:storage_\w+|admin\w*|extauth_\w+)$", pyre::NONE));

static UPPER_PATH: LazyLock<Re> = LazyLock::new(|| {
    let idents: Vec<&str> = ABOVE_CORE.iter().map(|(_, ident)| *ident).collect();
    let alt = idents.join("|");
    Re::new(
        &format!(r"\b(?:extern\s+crate\s+(?:{alt})\b|(?:{alt})\s*::)"),
        pyre::NONE,
    )
});

const PICO: &str = "wz-capi-pico";

/// The modules of the extension layer.
const EXTENSION_DOORS: [&str; 13] = [
    "e2e",
    "e2e_sender",
    "e2e_receiver",
    "instance_key",
    "replay_publisher",
    "replay_subscriber",
    "message_catalog",
    "message_payload",
    "transfer_receiver",
    "transfer_sender",
    "transfer_endpoint",
    "proto_file",
    "additional",
];

/// The versioned C interface the core exports for the doors.
const EXTENSION_INTERFACE: &str = "ext_interface";

/// The owned-value rule of the pico ABI, named beside the C names of `crate::abi` one item at a
/// time (declared there or in a module it re-exports whole, [`reexported_modules`]): the facts of an owned type (`TypeFacts`, which `impl_type_facts` writes), the one body
/// every owned type's drop runs (`obj_drop`) and a door's row in the test build's registry of
/// owned types (`owned_row`). A block protocol that holds no state of the core: it reads the block
/// it is handed and the facts of that block's type, which is the shape of the ABI's owned, moved
/// and dropped values a door's own type follows as the core's do. The gate holds it to that by
/// reading what each item a door names reaches in the module's text (`RuleModule::reach`).
const OWNED_VALUE_RULE: (&str, [&str; 4]) = (
    "abi",
    ["TypeFacts", "impl_type_facts", "obj_drop", "owned_row"],
);

const LIBRARY_CRATES: [&str; 2] = ["wz_app_frame", "wz_host_sync"];
const SESSION_CORE_IDENT: &str = "wz_session_core";
/// The modules of the session core that hold no state, which a door links for itself. A macro one of
/// them exports is named at the crate's root and is the module's ([`exported_macros`]).
const SESSION_CORE_LIBRARY: [&str; 9] = [
    "keyexpr_canon",
    "limit_binding",
    "policy",
    "quota",
    "replay_publisher",
    "replay_subscriber",
    "session_zid",
    "stream_supervisor",
    "text_out",
];
const EXTENSION_LIMITS: [&str; 6] = [
    "E2E_SENDER_SLOTS",
    "E2E_SUPERVISED_STREAMS",
    "INSTANCE_KEY_FIELDS",
    "INSTANCES_PER_MESSAGE",
    "MESSAGE_CATALOG_ENTRIES",
    "REPLAY_DEPTH_MAX",
];

/// What a path a door names reaches in the core: (module, item, whether the item is a type).
type Item = (String, String, bool);

/// A judgement: why a path is refused (none when it is not), and what it names.
type Judged = (Option<String>, Option<Item>);

const IDENT: &str = r"[A-Za-z_][A-Za-z0-9_]*";

static C_NAME: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^(?:z|zp|ze|zext|Z|ZP|_Z|ZEXT)_[A-Za-z0-9_]*$", pyre::NONE));
static LIB_MOD: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        &format!(r"^[ \t]*(pub(?:\s*\([^)]*\))?\s+)?mod\s+({IDENT})\s*[;{{]"),
        pyre::M,
    )
});
static USE_STMT: LazyLock<Re> = LazyLock::new(|| Re::new(r"(?<![\w])use\s+([^;]*);", pyre::NONE));
static USE_TOKEN: LazyLock<Re> =
    LazyLock::new(|| Re::new(&format!(r"::|[{{}},*]|{IDENT}"), pyre::NONE));
static PATH_TAIL: LazyLock<String> = LazyLock::new(|| format!(r"((?:{IDENT}\s*::\s*)*{IDENT})"));
static CRATE_INLINE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        &format!(r"(?<![\w:])(crate|super)\s*::\s*{}", *PATH_TAIL),
        pyre::NONE,
    )
});
static LITERAL_OPEN: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        &format!(r"\s*\{{\s*(?:{IDENT}\s*(?::(?!:)|,|\}})|\.\.)"),
        pyre::NONE,
    )
});
const NOT_A_LITERAL_AFTER: [&str; 11] = [
    "->", "struct", "enum", "union", "impl", "for", "trait", "type", "mut", "const", "dyn",
];
static FIELD_READ: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        &format!(r"(?<!\.)\.\s*({IDENT})\b(?!\s*(?:\(|::|!))"),
        pyre::NONE,
    )
});
static STRUCT_HEAD: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        &format!(r"\b(?:struct|union)\s+({IDENT})\b[^;{{(]*\{{"),
        pyre::NONE,
    )
});
static EXPORTED_MACRO: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        &format!(r"#\[\s*macro_export\b[^\]]*\]\s*(?:#\[[^\]]*\]\s*)*macro_rules!\s*({IDENT})"),
        pyre::NONE,
    )
});
static ATTRIBUTE: LazyLock<Re> = LazyLock::new(|| Re::new(r"#\[[^\]]*\]", pyre::NONE));
static FIELD_NAME: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        &format!(r"(pub(?:\s*\([^)]*\))?\s+)?({IDENT})\s*:"),
        pyre::NONE,
    )
});
static WORD_BEFORE: LazyLock<Re> = LazyLock::new(|| Re::new(r"(->|\w+)$", pyre::NONE));

const EXT_CRATE: &str = "wz-capi-pico-ext";
const VIEW_FILE: &str = "src/core_view.rs";
static NO_SIZE_DECL: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        &format!(r"\bstruct\s+({IDENT})\s*\{{\s*_opaque\s*:\s*\[\s*u8\s*;\s*0\s*\]\s*,?\s*\}}"),
        pyre::NONE,
    )
});
static BEHIND_A_POINTER: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        concat!(
            r"(?:\*\s*(?:const|mut)|&\s*(?:'\w+\s*)?(?:mut)?|\bNonNull\s*<",
            r"|\b(?:cast|cast_const|cast_mut|null|null_mut)\s*::\s*<)$",
        ),
        pyre::NONE,
    )
});

/// Where a module declares `name`: its visibility, qualifiers and kind.
fn decl(name: &str) -> Re {
    Re::new(
        &format!(
            concat!(
                r"^[ \t]*(pub(?:\s*\([^)]*\))?\s+)?",
                r#"((?:(?:const|unsafe|async|extern\s*\"[^\"]*\")\s+)*)"#,
                r"(fn|const|static|struct|enum|union|type|trait|mod)\s+(?:mut\s+)?{}\b",
            ),
            pyre::escape(name)
        ),
        pyre::M,
    )
}

/// The 1-based line of byte `pos`.
fn line_of(text: &str, pos: usize) -> usize {
    text[..pos].matches('\n').count() + 1
}

/// The first `n` characters of `s`.
fn head_chars(s: &str, n: usize) -> &str {
    s.char_indices().nth(n).map_or(s, |(i, _)| &s[..i])
}

/// The last `n` characters of `s[..end]` (`n` > 0).
fn chars_before(s: &str, end: usize, n: usize) -> &str {
    let before = &s[..end];
    let start = before.char_indices().rev().nth(n - 1).map_or(0, |(i, _)| i);
    &before[start..]
}

fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_string()
    } else {
        format!("{dir}/{name}")
    }
}

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

fn base(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// A directory of the tree: as the script shows it (the path cargo gave, made absolute) and as
/// the corpus holds it (relative to the root; none outside the tree).
#[derive(Clone, Debug)]
struct Place {
    shown: String,
    rel: Option<String>,
}

impl Place {
    fn join(&self, name: &str) -> Place {
        Place {
            shown: join(&self.shown, name),
            rel: self.rel.as_deref().map(|rel| join(rel, name)),
        }
    }

    fn parent(&self) -> Place {
        Place {
            shown: parent(&self.shown).to_string(),
            rel: self.rel.as_deref().map(|rel| parent(rel).to_string()),
        }
    }

    fn name(&self) -> &str {
        base(&self.shown)
    }
}

/// The tree a grading reads: the corpus and the roots a cargo path is made relative to.
struct Tree<'a> {
    corpus: &'a Corpus,
    roots: Vec<String>,
}

impl Tree<'_> {
    /// The directory of the manifest at `manifest` (an absolute path, as cargo gives it).
    fn manifest_dir(&self, manifest: &str) -> Place {
        let shown = parent(manifest).to_string();
        let rel = self.roots.iter().find_map(|root| {
            if shown == *root {
                Some(String::new())
            } else {
                shown.strip_prefix(&format!("{root}/")).map(str::to_string)
            }
        });
        Place { shown, rel }
    }

    fn file(&self, place: &Place) -> Option<&SourceFile> {
        self.corpus.file(place.rel.as_deref()?)
    }

    /// Every file under `place`, in the corpus's order (Python's order of paths).
    fn files_under(&self, place: &Place) -> Vec<&SourceFile> {
        let Some(rel) = place.rel.as_deref() else {
            return Vec::new();
        };
        let prefix = if rel.is_empty() {
            String::new()
        } else {
            format!("{rel}/")
        };
        self.corpus
            .files_in(&[format!("{prefix}**")])
            .filter(|f| f.path().starts_with(&prefix))
            .collect()
    }

    /// The path of `file` below `place`.
    fn below<'f>(&self, place: &Place, file: &'f SourceFile) -> &'f str {
        let rel = place.rel.as_deref().unwrap_or("");
        if rel.is_empty() {
            file.path()
        } else {
            &file.path()[rel.len() + 1..]
        }
    }

    /// The Rust files under `place` that no `target` directory below it holds.
    fn rust_files(&self, place: &Place) -> Vec<&SourceFile> {
        self.files_under(place)
            .into_iter()
            .filter(|f| {
                let below = self.below(place, f);
                below.ends_with(".rs") && !below.split('/').any(|part| part == "target")
            })
            .collect()
    }
}

/// The text of a Rust file with comments and literal bodies blanked, lines in place.
fn code(file: &SourceFile) -> Result<String, String> {
    file.stripped(Literals::Blank)
        .map(str::to_string)
        .map_err(|e| e.to_string())
}

/// `body` of `file` with each node only a test build compiles blanked, lines in place: what a door
/// or the core links, which its tests are no part of.
fn linked(file: &SourceFile, body: &str) -> Result<String, String> {
    let mut linked = body.as_bytes().to_vec();
    for span in file.syntax().map_err(|e| e.to_string())?.test_spans() {
        for byte in &mut linked[span.clone()] {
            if *byte != b'\n' {
                *byte = b' ';
            }
        }
    }
    String::from_utf8(linked).map_err(|e| e.to_string())
}

fn text(file: &SourceFile) -> Result<&str, String> {
    file.text().map_err(|e| e.to_string())
}

fn str_of<'v>(value: &'v Value, key: &str) -> Option<&'v str> {
    value.get(key).and_then(Value::as_str)
}

/// A string field the script reads as true: present and not empty.
fn truthy<'v>(value: &'v Value, key: &str) -> Option<&'v str> {
    str_of(value, key).filter(|s| !s.is_empty())
}

fn dependencies(pkg: &Value) -> &[Value] {
    pkg.get("dependencies")
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn dep_kind(dep: &Value) -> String {
    let kind = truthy(dep, "kind").unwrap_or("normal");
    match truthy(dep, "target") {
        Some(target) => format!("{kind} ({target})"),
        None => kind.to_string(),
    }
}

/// `{package name: package}` of the workspace's members.
fn members(meta: &Value) -> BTreeMap<&str, &Value> {
    let ids: BTreeSet<&str> = meta
        .get("workspace_members")
        .and_then(Value::as_array)
        .map(|ids| ids.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let mut out = BTreeMap::new();
    for pkg in meta
        .get("packages")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice)
    {
        if str_of(pkg, "id").is_some_and(|id| ids.contains(id)) {
            out.insert(str_of(pkg, "name").unwrap_or(""), pkg);
        }
    }
    out
}

/// The server-layer module stems directly under `src`: a `<stem>.rs` file or a directory.
fn server_modules(tree: &Tree, src: &Place) -> BTreeSet<String> {
    let mut stems = BTreeSet::new();
    for file in tree.files_under(src) {
        let below = tree.below(src, file);
        let stem = match below.split_once('/') {
            Some((dir, _)) => dir,
            None => match below.strip_suffix(".rs") {
                Some(stem) if !stem.is_empty() => stem,
                _ => continue,
            },
        };
        if SERVER_STEM.match_(stem).is_some() {
            stems.insert(stem.to_string());
        }
    }
    stems
}

/// Every `path` a manifest states, whatever states it: a dependency of any kind or target, a patch,
/// the root of a target.
fn stated_paths<'t>(table: &'t toml::Table, out: &mut Vec<&'t str>) {
    for (key, value) in table {
        match value {
            toml::Value::String(path) if key == "path" => out.push(path),
            toml::Value::Table(inner) => stated_paths(inner, out),
            toml::Value::Array(rows) => {
                for inner in rows.iter().filter_map(toml::Value::as_table) {
                    stated_paths(inner, out);
                }
            }
            _ => {}
        }
    }
}

/// The findings over a workspace's metadata and its core's source, and a census.
fn grade(meta: &Value, in_core: &[&str], tree: &Tree) -> Result<(Vec<String>, String), String> {
    let mut findings = Vec::new();
    let pkgs = members(meta);
    if pkgs.is_empty() {
        return Err("the workspace metadata lists no member package".to_string());
    }
    let Some(core) = pkgs.get(CORE) else {
        return Err(format!("{CORE} is not a workspace member"));
    };
    let core_dir = tree.manifest_dir(str_of(core, "manifest_path").unwrap_or(""));
    let core_src = core_dir.join("src");
    if tree.files_under(&core_src).is_empty() {
        return Err(format!("{}: no source directory", core_src.shown));
    }

    // 1. The modules still in core.
    let found = server_modules(tree, &core_src);
    let listed: BTreeSet<&str> = in_core.iter().copied().collect();
    let upper_names: Vec<&str> = UPPER.iter().map(|(name, _)| *name).collect();
    for stem in found.iter().filter(|s| !listed.contains(s.as_str())) {
        findings.push(format!(
            "{CORE}/src/{stem} is a server-layer module that is not in IN_CORE: write it in its \
             upper crate ({}), not in the core",
            upper_names.join(", ")
        ));
    }
    for stem in listed.iter().filter(|s| !found.contains(**s)) {
        findings.push(format!(
            "IN_CORE names {stem}, and {CORE}/src has no such module: it has moved, so delete \
             its name from IN_CORE (the list only shrinks)"
        ));
    }

    // 2. The graph.
    let above = |name: &str| ABOVE_CORE.iter().any(|(n, _)| *n == name);
    for dep in dependencies(core) {
        let name = str_of(dep, "name").unwrap_or("");
        if above(name) {
            findings.push(format!(
                "{CORE} has a {} dependency on {name}: the core never depends on an upper crate \
                 (a test that needs it moves to {name})",
                dep_kind(dep)
            ));
        }
    }
    let present_upper: Vec<&str> = ABOVE_CORE
        .iter()
        .map(|(name, _)| *name)
        .filter(|name| pkgs.contains_key(name))
        .collect();
    for upper in &present_upper {
        let normal = dependencies(pkgs[upper]).iter().any(|d| {
            truthy(d, "kind").is_none()
                && truthy(d, "target").is_none()
                && str_of(d, "name") == Some(CORE)
        });
        if !normal {
            findings.push(format!(
                "{upper} has no normal dependency on {CORE}: an upper crate is built on the core"
            ));
        }
    }

    // 9. The platform below the core: its edges reach no member outside its row.
    for (platform, allowed) in BELOW_CORE {
        let Some(pkg) = pkgs.get(platform) else {
            return Err(format!("{platform} is not a workspace member"));
        };
        let mut shown: Vec<&str> = allowed.to_vec();
        shown.sort_unstable();
        let shown = if shown.is_empty() {
            "none".to_string()
        } else {
            shown.join(", ")
        };
        for dep in dependencies(pkg) {
            let Some(name) = str_of(dep, "name") else {
                continue;
            };
            let in_tests = truthy(dep, "kind") == Some("dev") && TEST_FIXTURES.contains(&name);
            if pkgs.contains_key(name) && !allowed.contains(&name) && !in_tests {
                findings.push(format!(
                    "{platform} has a {} dependency on {name}: the platform is built on no crate \
                     of the stack above it (BELOW_CORE allows {shown})",
                    dep_kind(dep)
                ));
            }
        }
    }

    for fixtures in TEST_FIXTURES {
        let Some(pkg) = pkgs.get(fixtures) else {
            return Err(format!("{fixtures} is not a workspace member"));
        };
        for dep in dependencies(pkg) {
            let name = str_of(dep, "name").unwrap_or("");
            if pkgs.contains_key(name) && !TEST_FIXTURES.contains(&name) {
                findings.push(format!(
                    "{fixtures} has a {} dependency on {name}: a crate below the core uses it in \
                     its tests (TEST_FIXTURES), so it names no member of the workspace outside \
                     that list",
                    dep_kind(dep)
                ));
            }
        }
    }

    // 10. The fuzz workspace: no manifest beside it names a path of it.
    let crates_dir = core_dir.parent();
    let fuzz = crates_dir.join(FUZZ).rel.unwrap_or_default();
    let in_fuzz = |path: &str| {
        path.strip_prefix(fuzz.as_str())
            .is_some_and(|below| below.is_empty() || below.starts_with('/'))
    };
    let mut manifests = 0;
    for file in tree.files_under(&crates_dir) {
        if base(file.path()) != "Cargo.toml" || in_fuzz(file.path()) {
            continue;
        }
        manifests += 1;
        let mut paths = Vec::new();
        stated_paths(file.toml().map_err(|e| e.to_string())?, &mut paths);
        for path in paths {
            if in_fuzz(&normpath(&join(parent(file.path()), path))) {
                findings.push(format!(
                    "{} names {path}, a path of the fuzz workspace: a fuzz target is built on the \
                     product and no crate of the product on it (what both use lies in a crate of \
                     the product)",
                    tree.below(&crates_dir, file)
                ));
            }
        }
    }
    if manifests == 0 {
        return Err(format!("{}: no manifest", crates_dir.shown));
    }

    // 3. The source.
    let rust_files = tree.rust_files(&core_dir);
    if rust_files.is_empty() {
        return Err(format!("{}: no Rust source", core_dir.shown));
    }
    for file in &rust_files {
        let body = text(file)?;
        for (i, line) in splitlines(body).into_iter().enumerate() {
            if UPPER_PATH.search(line).is_some() {
                findings.push(format!(
                    "{}:{} names an upper crate's path: {}",
                    tree.below(&crates_dir, file),
                    i + 1,
                    head_chars(strip(line), 120)
                ));
            }
        }
    }

    let census = format!(
        "{} server module(s) still in {CORE} of {} listed; {} of {} upper crate(s) built; {} \
         platform crate(s) read; {} core Rust file(s) read; {manifests} manifest(s) read",
        found.len(),
        listed.len(),
        present_upper.len(),
        ABOVE_CORE.len(),
        BELOW_CORE.len(),
        rust_files.len()
    );
    Ok((findings, census))
}

/// `{module: strictly pub}` of the modules the crate root declares.
fn lib_modules(root_code: &str) -> BTreeMap<String, bool> {
    let mut mods: BTreeMap<String, bool> = BTreeMap::new();
    for m in LIB_MOD.finditer(root_code) {
        let is_pub = strip(m.get(1).unwrap_or("")) == "pub";
        let slot = mods.entry(m.g(2).to_string()).or_insert(false);
        *slot = *slot || is_pub;
    }
    mods
}

/// The file of module `module` of the crate whose source is `src`.
fn module_file<'t>(tree: &'t Tree, src: &Place, module: &str) -> Option<&'t SourceFile> {
    [format!("{module}.rs"), format!("{module}/mod.rs")]
        .iter()
        .find_map(|candidate| tree.file(&src.join(candidate)))
}

/// Each leaf of a `use` tree: its path and the name it binds (none for a glob).
fn use_leaves(tree: &str) -> Vec<(Vec<String>, Option<String>)> {
    let tokens = USE_TOKEN.findall(tree);
    let mut pos = 0usize;
    parse_use(&tokens, &mut pos, &[])
}

type Leaves = Vec<(Vec<String>, Option<String>)>;

fn parse_use(tokens: &[String], pos: &mut usize, prefix: &[String]) -> Leaves {
    let mut segs: Vec<String> = prefix.to_vec();
    if *pos < tokens.len() && tokens[*pos] == "::" {
        *pos += 1;
    }
    while *pos < tokens.len() {
        let tok = tokens[*pos].as_str();
        if tok == "{" {
            *pos += 1;
            let mut leaves = Leaves::new();
            while *pos < tokens.len() && tokens[*pos] != "}" {
                if tokens[*pos] == "," {
                    *pos += 1;
                    continue;
                }
                let before = *pos;
                leaves.extend(parse_use(tokens, pos, &segs));
                if *pos == before {
                    *pos += 1;
                }
            }
            *pos += 1;
            return leaves;
        }
        if tok == "*" {
            *pos += 1;
            return vec![(segs, None)];
        }
        if tok == "}" || tok == "," {
            break;
        }
        segs.push(tok.to_string());
        *pos += 1;
        if *pos < tokens.len() && tokens[*pos] == "::" {
            *pos += 1;
            continue;
        }
        if *pos + 1 < tokens.len() && tokens[*pos] == "as" {
            let alias = tokens[*pos + 1].clone();
            *pos += 2;
            return vec![(segs, Some(alias))];
        }
        let last = segs.last().cloned();
        return vec![(segs, last)];
    }
    match segs.last().cloned() {
        Some(last) => vec![(segs, Some(last))],
        None => Vec::new(),
    }
}

/// `[(field, strictly pub)]` of the braced struct `name` in `text`; none for none.
fn struct_fields(text: &str, name: &str) -> Option<Vec<(String, bool)>> {
    STRUCT_HEAD
        .finditer(text)
        .into_iter()
        .find(|head| head.g(1) == name)
        .map(|head| fields_from(text, head.end()))
}

fn fields_from(text: &str, start: usize) -> Vec<(String, bool)> {
    let bytes = text.as_bytes();
    let (mut depth, mut i) = (1i64, start);
    while i < bytes.len() && depth != 0 {
        match bytes[i] {
            b'{' => depth += 1,
            b'}' => depth -= 1,
            _ => {}
        }
        i += 1;
    }
    let end = if depth == 0 {
        i - 1
    } else {
        // `text[start : i - 1]` of a text that ends unclosed drops its last character.
        text.char_indices()
            .next_back()
            .map_or(start, |(last, _)| last.max(start))
    };
    let body = &text[start..end];
    let mut parts: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut depth = 0i64;
    let mut previous: Option<char> = None;
    for ch in body.chars() {
        if "<([{".contains(ch) {
            depth += 1;
        } else if ")]}".contains(ch) || (ch == '>' && previous != Some('-')) {
            depth -= 1;
        }
        if ch == ',' && depth == 0 {
            parts.push(std::mem::take(&mut cur));
        } else {
            cur.push(ch);
        }
        previous = Some(ch);
    }
    parts.push(cur);
    let mut fields = Vec::new();
    for part in parts {
        let part = ATTRIBUTE.sub_str(&part, " ");
        let part = strip(&part);
        if let Some(m) = FIELD_NAME.match_(part) {
            fields.push((m.g(2).to_string(), strip(m.get(1).unwrap_or("")) == "pub"));
        }
    }
    fields
}

/// The field names of every braced struct `text` declares.
fn own_fields(text: &str) -> BTreeSet<String> {
    STRUCT_HEAD
        .finditer(text)
        .into_iter()
        .flat_map(|head| fields_from(text, head.end()))
        .map(|(name, _)| name)
        .collect()
}

/// (why `name` of a core module is no C ABI item, or none; whether it is a struct, which a
/// literal could name; a type a macro declares is taken for one by its `_t`).
fn judge_item(text: &str, name: &str) -> (Option<String>, bool) {
    let decls = decl(name).finditer(text);
    if decls.is_empty() {
        if C_NAME.match_(name).is_some() {
            return (None, name.ends_with("_t"));
        }
        return (
            Some(
                "which its module declares nowhere the gate can read and which is no C name \
                 (an item a macro declares passes under a pico or `zext` name)"
                    .to_string(),
            ),
            false,
        );
    }
    let mut reasons = Vec::new();
    for d in &decls {
        let vis = strip(d.get(1).unwrap_or(""));
        let (quals, kind) = (d.g(2), d.g(3));
        if vis != "pub" {
            let shown = if vis.is_empty() { "private" } else { vis };
            reasons.push(format!("which is `{shown}` to the core, not its C ABI"));
        } else if kind == "fn" && !quals.contains("extern") {
            reasons.push("a Rust function of the core, which a C caller cannot call".to_string());
        } else if kind == "trait" || kind == "mod" {
            reasons.push(format!("a {kind} of the core, which the C ABI has none of"));
        } else {
            return (None, kind == "struct" || kind == "union");
        }
    }
    (reasons.into_iter().next(), false)
}

/// The modules of the crate the owned-value rule may reach: its own, the codes its bodies answer,
/// the panic guard every export runs under and the test build's registry of owned types. A module
/// past these is state of the core, which the rule would carry into a door that follows it.
const OWNED_VALUE_REACH: [&str; 4] = ["abi", "result", "ffi", "owned_rows"];

/// The words a module's item is declared with.
const ITEM_KINDS: [&str; 8] = [
    "fn",
    "struct",
    "enum",
    "union",
    "const",
    "static",
    "type",
    "macro_rules",
];

/// Words of the language, which name no item of a module.
const KEYWORDS: [&str; 38] = [
    "as", "break", "const", "continue", "crate", "else", "enum", "extern", "fn", "for", "if",
    "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return", "self",
    "Self", "static", "struct", "super", "trait", "type", "union", "unsafe", "use", "where",
    "while", "Some", "None", "Ok", "Err",
];

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Each identifier of `text` with its start.
fn idents(text: &str) -> Vec<(usize, &str)> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if (b.is_ascii_alphabetic() || b == b'_') && (i == 0 || !is_ident_byte(bytes[i - 1])) {
            let start = i;
            while i < bytes.len() && is_ident_byte(bytes[i]) {
                i += 1;
            }
            out.push((start, &text[start..i]));
        } else {
            i += 1;
        }
    }
    out
}

/// The first byte at or after `i` that is no white space.
fn skip_space(text: &str, mut i: usize) -> usize {
    let bytes = text.as_bytes();
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

/// The end of the bracketed group that opens at `open`, past its closing bracket.
fn group_end(text: &str, open: usize) -> usize {
    let mut depth = 0usize;
    for (k, b) in text.bytes().enumerate().skip(open) {
        match b {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return k + 1;
                }
            }
            _ => {}
        }
    }
    text.len()
}

/// The end of the declaration read from `i`: past its body's braces, or past its `;`.
fn item_end(text: &str, mut i: usize) -> usize {
    let bytes = text.as_bytes();
    while i < bytes.len() {
        match bytes[i] {
            b'(' | b'[' => i = group_end(text, i),
            b'{' => return group_end(text, i),
            b';' => return i + 1,
            _ => i += 1,
        }
    }
    text.len()
}

/// Whether the text before a `{` opens an `impl` block, its attributes read past.
fn opens_impl(head: &str) -> bool {
    let mut bare = head.as_bytes().to_vec();
    let mut i = 0;
    while i < head.len() {
        if bare[i] == b'#' {
            let open = skip_space(head, i + 1 + usize::from(head[i + 1..].starts_with('!')));
            if head.as_bytes().get(open) == Some(&b'[') {
                let end = group_end(head, open);
                bare[i..end].fill(b' ');
                i = end;
                continue;
            }
        }
        i += 1;
    }
    let bare = String::from_utf8_lossy(&bare);
    let words: Vec<&str> = idents(&bare).into_iter().map(|(_, w)| w).collect();
    matches!(words.as_slice(), ["impl", ..] | ["unsafe", "impl", ..])
}

/// Whether each byte of `text` is at the top of its module or in one of its `impl` blocks.
fn outer_bytes(text: &str) -> Vec<bool> {
    let mut out = vec![false; text.len()];
    let mut blocks: Vec<bool> = Vec::new();
    let mut head = 0;
    for (k, b) in text.bytes().enumerate() {
        out[k] = blocks.is_empty() || blocks == [true];
        match b {
            b'{' => {
                blocks.push(opens_impl(&text[head..k]));
                head = k + 1;
            }
            b'}' => {
                blocks.pop();
                head = k + 1;
            }
            b';' => head = k + 1,
            _ => {}
        }
    }
    out
}

/// The words of a macro's pattern or call it is matched by: each identifier, `@` and all where it
/// has one, but a metavariable (`$x`) and its fragment (`:ty`).
fn literal_words(text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    idents(text)
        .into_iter()
        .filter(|(at, _)| {
            let before = text[..*at].trim_end();
            *at == 0
                || (bytes[at - 1] != b'$' && !(before.ends_with(':') && !before.ends_with("::")))
        })
        .map(|(at, word)| {
            if at > 0 && bytes[at - 1] == b'@' {
                format!("@{word}")
            } else {
                word.to_string()
            }
        })
        .collect()
}

/// Whether `words` holds each of `wanted`, in its order.
fn in_order(wanted: &[String], words: &[String]) -> bool {
    let mut left = wanted.iter().peekable();
    for word in words {
        if left.peek() == Some(&word) {
            left.next();
        }
    }
    left.peek().is_none()
}

/// The arms of the macro `macro_rules! name { ... }` as (the words of its pattern, its body).
fn macro_arms(text: &str) -> Vec<(Vec<String>, &str)> {
    let (Some(open), Some(close)) = (text.find('{'), text.rfind('}')) else {
        return Vec::new();
    };
    let inner = &text[open + 1..close];
    let mut arms = Vec::new();
    let mut k = 0;
    loop {
        while k < inner.len()
            && (inner.as_bytes()[k].is_ascii_whitespace() || inner.as_bytes()[k] == b';')
        {
            k += 1;
        }
        if k >= inner.len() || !matches!(inner.as_bytes()[k], b'(' | b'[' | b'{') {
            break;
        }
        let pattern_end = group_end(inner, k);
        let pattern = &inner[k + 1..pattern_end - 1];
        k = skip_space(inner, pattern_end);
        if !inner[k..].starts_with("=>") {
            break;
        }
        k = skip_space(inner, k + 2);
        let body_end = group_end(inner, k);
        arms.push((literal_words(pattern), &inner[k..body_end]));
        k = body_end;
    }
    arms
}

/// Whether `segs` names one item of the owned-value rule.
fn names_owned_rule(segs: &[String]) -> bool {
    segs.len() == 3
        && segs[1] == OWNED_VALUE_RULE.0
        && OWNED_VALUE_RULE.1.contains(&segs[2].as_str())
}

/// What a door's call of the macro `item` it names at `pos` hands it, or none where the door
/// names `item` and calls it not there.
fn macro_call<'c>(code: &'c str, pos: usize, item: &str) -> Option<&'c str> {
    let (at, word) = idents(&code[pos..])
        .into_iter()
        .find(|(_, word)| *word == item)?;
    let bang = skip_space(code, pos + at + word.len());
    if !code[bang..].starts_with('!') {
        return None;
    }
    let open = skip_space(code, bang + 1);
    if !matches!(code.as_bytes().get(open), Some(b'(' | b'[' | b'{')) {
        return None;
    }
    Some(&code[open + 1..group_end(code, open) - 1])
}

/// `crate::abi` and the modules it re-exports whole (`reexported_modules`), by name: the rule's
/// items are named through the ABI wherever one of them declares them.
type RuleModules = Vec<(String, RuleModule)>;

/// The modules `text` re-exports whole at its top (`pub(crate) use crate::m::*;`), whose items it
/// names as its own.
fn reexported_modules(text: &str) -> Vec<String> {
    let outer = outer_bytes(text);
    let words = idents(text);
    let mut out = Vec::new();
    for w in words.windows(3) {
        let ((at, keyword), (root_at, root), (name_at, name)) = (w[0], w[1], w[2]);
        if keyword != "use" || root != "crate" || !outer[at] {
            continue;
        }
        let public = text[..at].trim_end();
        let path: String = text[root_at + root.len()..name_at]
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        let tail: String = text[name_at + name.len()..]
            .chars()
            .take_while(|c| *c != ';')
            .filter(|c| !c.is_whitespace())
            .collect();
        if (public.ends_with("pub") || public.ends_with("pub(crate)"))
            && path == "::"
            && tail == "::*"
        {
            out.push(name.to_string());
        }
    }
    out
}

/// `crate::abi`'s text read for the owned-value rule: each item it declares at its top or in an
/// `impl` block, by name. A declaration in a macro's body is the macro's template, and one in a
/// test module the tests'; neither is an item of the rule.
struct RuleModule {
    text: Rc<str>,
    /// Each item's declarations, as (start, end, whether it is a macro).
    items: HashMap<String, Vec<(usize, usize, bool)>>,
}

impl RuleModule {
    fn new(text: Rc<str>) -> Self {
        let outer = outer_bytes(&text);
        let words = idents(&text);
        let mut items: HashMap<String, Vec<(usize, usize, bool)>> = HashMap::new();
        for pair in words.windows(2) {
            let ((at, kind), (name_at, name)) = (pair[0], pair[1]);
            if !ITEM_KINDS.contains(&kind) || KEYWORDS.contains(&name) || !outer[at] {
                continue;
            }
            let gap = &text[at + kind.len()..name_at];
            let joined = if kind == "macro_rules" {
                gap.trim_start().starts_with('!') && gap.trim_start()[1..].trim().is_empty()
            } else {
                !gap.is_empty() && gap.trim().is_empty()
            };
            let after = text
                .as_bytes()
                .get(skip_space(&text, name_at + name.len()))
                .copied();
            let shaped = match kind {
                "const" | "static" => after == Some(b':'),
                "fn" => matches!(after, Some(b'(' | b'<')),
                _ => true,
            };
            if joined && shaped {
                items.entry(name.to_string()).or_default().push((
                    at,
                    item_end(&text, name_at + name.len()),
                    kind == "macro_rules",
                ));
            }
        }
        RuleModule { text, items }
    }

    /// What the rule's item `name` reaches past [`OWNED_VALUE_REACH`]: each `crate::m` or
    /// `$crate::m` its text names, with the item of the module whose text names it, and in turn
    /// the text of each item of the module it calls, names as a type or invokes; of a macro the arm
    /// `call` matches first, every arm where the door names the macro and calls it not. None when
    /// the module declares no item `name`.
    fn reach(&self, name: &str, call: Option<&str>) -> Option<BTreeSet<(String, String)>> {
        self.items.get(name)?;
        let mut found = BTreeSet::new();
        let mut seen: BTreeSet<(String, Option<String>)> = BTreeSet::new();
        let mut todo = vec![(name.to_string(), call.map(str::to_string))];
        while let Some((item, call)) = todo.pop() {
            if !seen.insert((item.clone(), call.clone())) {
                continue;
            }
            for &(start, end, is_macro) in self.items.get(&item).map_or(&[][..], Vec::as_slice) {
                let whole = &self.text[start..end];
                let texts: Vec<&str> = if !is_macro {
                    vec![whole]
                } else {
                    let arms = macro_arms(whole);
                    match &call {
                        None => arms.into_iter().map(|(_, body)| body).collect(),
                        Some(call) => {
                            let words = literal_words(call);
                            arms.into_iter()
                                .find(|(wanted, _)| in_order(wanted, &words))
                                .map(|(_, body)| body)
                                .into_iter()
                                .collect()
                        }
                    }
                };
                for text in texts {
                    self.read_reach(&item, text, &mut found, &mut todo);
                }
            }
        }
        found.retain(|(module, _)| !OWNED_VALUE_REACH.contains(&module.as_str()));
        Some(found)
    }

    /// The modules `text`, of the item `item`, names, and the items of this module it reaches.
    fn read_reach(
        &self,
        item: &str,
        text: &str,
        found: &mut BTreeSet<(String, String)>,
        todo: &mut Vec<(String, Option<String>)>,
    ) {
        let words = idents(text);
        for (w, &(at, word)) in words.iter().enumerate() {
            let end = at + word.len();
            if word == "crate" && text[end..].starts_with("::") {
                if let Some(&(_, module)) = words.get(w + 1) {
                    found.insert((module.to_string(), item.to_string()));
                }
                continue;
            }
            if !self.items.contains_key(word) {
                continue;
            }
            if text[..at].ends_with("::") {
                // A path's last name is this module's only under this module or one of its items.
                let owner = text[..at - 2].trim_end();
                let named = w > 0 && words[w - 1].0 + words[w - 1].1.len() == owner.len();
                if !named
                    || !(self.items.contains_key(words[w - 1].1)
                        || matches!(words[w - 1].1, "abi" | "Self"))
                {
                    continue;
                }
            }
            let mut next = skip_space(text, end);
            if text[next..].starts_with('!') {
                let open = skip_space(text, next + 1);
                if matches!(text.as_bytes().get(open), Some(b'(' | b'[' | b'{')) {
                    let close = group_end(text, open);
                    todo.push((
                        word.to_string(),
                        Some(text[open + 1..close - 1].to_string()),
                    ));
                }
                continue;
            }
            if text[next..].starts_with("::<") {
                next = text[next..]
                    .find('>')
                    .map_or(text.len(), |gt| skip_space(text, next + gt + 1));
            }
            if text[next..].starts_with('(') || word.starts_with(|c: char| c.is_ascii_uppercase()) {
                todo.push((word.to_string(), None));
            }
        }
    }
}

/// The macros the library modules of the session core export at its root, by name: of the core whose
/// source is `core_src`, each module's file and the files under its directory read.
fn exported_macros(tree: &Tree, core_src: &Place) -> Result<BTreeSet<String>, String> {
    let mut out = BTreeSet::new();
    for file in tree.rust_files(core_src) {
        let below = tree.below(core_src, file);
        let module = match below.split_once('/') {
            Some((dir, _)) => dir,
            None => below.trim_end_matches(".rs"),
        };
        if SESSION_CORE_LIBRARY.contains(&module) {
            out.extend(EXPORTED_MACRO.findall(&code(file)?));
        }
    }
    Ok(out)
}

/// Why a path into another crate of the stack is refused, or none; `macros` the macros of the
/// session core's library modules.
fn judge_external(segs: &[String], macros: &BTreeSet<String>) -> Option<&'static str> {
    let root = segs[0].as_str();
    if LIBRARY_CRATES.contains(&root) || below_core(root) {
        return None;
    }
    if root != SESSION_CORE_IDENT {
        return Some(
            "a crate of the core's own (its engine, port or runtime), whose state the interface \
             carries",
        );
    }
    if segs.len() < 2 {
        return Some("the session core whole");
    }
    let module = segs[1].as_str();
    if module == "caps" {
        let item = segs.get(2).map(String::as_str);
        if !item.is_some_and(|item| EXTENSION_LIMITS.contains(&item)) {
            return Some(
                "a build limit that is not the additional features' own: the core's limits are \
                 read through the interface",
            );
        }
        return None;
    }
    let a_macro = segs.len() == 2 && macros.contains(module);
    if !a_macro && !SESSION_CORE_LIBRARY.contains(&module) {
        return Some(
            "a module of the session core that is not one of the library modules a door links",
        );
    }
    None
}

/// Whether the type named at `body[start..end]` opens a struct literal there.
fn opens_literal(body: &str, start: usize, end: usize) -> bool {
    if LITERAL_OPEN.match_(&body[end..]).is_none() {
        return false;
    }
    let before = rstrip(&body[..start]);
    match WORD_BEFORE.search(before) {
        Some(word) => !NOT_A_LITERAL_AFTER.contains(&word.g(1)),
        None => true,
    }
}

/// The grading of rules 4 to 8 over the pico crate's `src`: what every door shares.
struct Ext<'a> {
    tree: &'a Tree<'a>,
    src: &'a Place,
    mods: BTreeMap<String, bool>,
    held: &'a Held,
    doors: &'a BTreeSet<String>,
    deps: &'a BTreeSet<String>,
    /// The macros of the session core's library modules.
    macros: BTreeSet<String>,
    texts: RefCell<HashMap<String, Option<Rc<str>>>>,
    findings: Vec<String>,
    graded: usize,
    /// `crate::abi` and each module it re-exports whole, by name, read for the owned-value rule
    /// once it is asked for (None inside: no file).
    rule: RefCell<Option<Option<Rc<RuleModules>>>>,
}

/// One door being graded.
struct Door<'d> {
    rel: String,
    code: &'d str,
    referenced: BTreeSet<(String, String)>,
}

impl Ext<'_> {
    fn module_text(&self, module: &str) -> Result<Option<Rc<str>>, String> {
        if let Some(text) = self.texts.borrow().get(module) {
            return Ok(text.clone());
        }
        let text = match module_file(self.tree, self.src, module) {
            Some(file) => Some(Rc::from(code(file)?)),
            None => None,
        };
        self.texts
            .borrow_mut()
            .insert(module.to_string(), text.clone());
        Ok(text)
    }

    fn rule_module(&self) -> Result<Option<Rc<RuleModules>>, String> {
        if let Some(rule) = self.rule.borrow().as_ref() {
            return Ok(rule.clone());
        }
        let rule = match self.module_text(OWNED_VALUE_RULE.0)? {
            None => None,
            Some(text) => {
                let mut modules = vec![(OWNED_VALUE_RULE.0.to_string(), RuleModule::new(text))];
                for name in reexported_modules(&modules[0].1.text) {
                    if let Some(text) = self.module_text(&name)? {
                        modules.push((name, RuleModule::new(text)));
                    }
                }
                Some(Rc::new(modules))
            }
        };
        *self.rule.borrow_mut() = Some(rule.clone());
        Ok(rule)
    }

    /// Why the owned-value rule's item `item`, which a door names at `pos`, is refused, or none:
    /// what it reaches past the rule's modules, of a macro through the arm the door's call matches.
    fn owned_rule_why(
        &self,
        door: &Door,
        item: &str,
        pos: usize,
    ) -> Result<Option<String>, String> {
        let module = OWNED_VALUE_RULE.0;
        let Some(rules) = self.rule_module()? else {
            return Ok(Some(format!(
                "which the gate cannot hold to the owned-value rule: `crate::{module}` has no file \
                 it can find"
            )));
        };
        let call = macro_call(door.code, pos, item);
        let Some(reached) = rules.iter().find_map(|(_, rule)| rule.reach(item, call)) else {
            return Ok(Some(format!(
                "which `crate::{module}` declares nowhere the gate can read, so the gate cannot \
                 hold it to the owned-value rule"
            )));
        };
        let own = |module: &String| rules.iter().any(|(name, _)| name == module);
        Ok(reached.into_iter().find(|(reached, _)| !own(reached)).map(|(reached, through)| {
            format!(
                "whose owned-value rule reaches `crate::{reached}` through `{through}`, state of the \
                 core the rule holds none of (it names `crate::{{{}}}` only)",
                OWNED_VALUE_REACH.join(", ")
            )
        }))
    }

    fn refuse(&mut self, door: &Door, pos: usize, text: &str, why: &str) {
        self.findings.push(format!(
            "{}:{} names `{text}`, {why}: an extension door reaches the core through the pico ABI \
             and `crate::{EXTENSION_INTERFACE}` only",
            door.rel,
            line_of(door.code, pos)
        ));
    }

    fn literal(&mut self, door: &Door, item: &Item, pos: usize, shown: &str) -> Result<(), String> {
        let text = self.module_text(&item.0)?;
        let fields = text
            .as_deref()
            .and_then(|text| struct_fields(text, &item.1));
        let shown = format!("{shown} {{ .. }}");
        match fields {
            None => self.refuse(
                door,
                pos,
                &shown,
                "a struct literal of a core type whose fields the gate cannot read (a type a \
                 macro declares), made through its C doors instead",
            ),
            Some(fields) => {
                if let Some((hidden, _)) = fields.iter().find(|(_, is_pub)| !is_pub) {
                    let why = format!(
                        "a struct literal of a core type whose field `{hidden}` is the core's own"
                    );
                    self.refuse(door, pos, &shown, &why);
                }
            }
        }
        Ok(())
    }

    fn judge_crate(&self, segs: &[String], glob: bool) -> Result<Judged, String> {
        let refused = |why: String| -> Result<Judged, String> { Ok((Some(why), None)) };
        if segs.len() < 2 {
            return refused("the crate root itself".to_string());
        }
        let (module, rest) = (segs[1].as_str(), &segs[2..]);
        if self.doors.contains(module) || self.held.whole.contains(module) {
            return Ok((None, None));
        }
        if let Some(helpers) = self.held.helpers.get(module) {
            if glob || rest.is_empty() || !helpers.contains(&rest[0]) || rest.len() > 1 {
                let named: Vec<&str> = helpers.iter().map(String::as_str).collect();
                return refused(format!(
                    "which is not one of the boundary helpers the doors' library gives its own \
                     `crate::{module}` ({})",
                    named.join(", ")
                ));
            }
            return Ok((None, None));
        }
        if module == OWNED_VALUE_RULE.0
            && !glob
            && rest.len() == 1
            && OWNED_VALUE_RULE.1.contains(&rest[0].as_str())
        {
            return Ok((None, None));
        }
        if module == EXTENSION_INTERFACE {
            if glob || rest.is_empty() || rest[0] == "self" {
                return refused(
                    "the interface module whole (its items are named one by one)".to_string(),
                );
            }
            if rest.len() > 1 {
                return refused(format!(
                    "an associated item of the interface's `{}`, which C has no way to call",
                    rest[0]
                ));
            }
        } else {
            match self.mods.get(module) {
                None => {
                    if rest.is_empty() && !glob && C_NAME.match_(module).is_some() {
                        return Ok((None, None));
                    }
                    return refused(
                        "which is no module of the crate root and no C name of it".to_string(),
                    );
                }
                Some(false) => return refused("a private module of the core".to_string()),
                Some(true) => {}
            }
        }
        if glob {
            return refused(
                "a glob of a core module, whose items the gate cannot hold to the ABI".to_string(),
            );
        }
        if rest.is_empty() || rest[0] == "self" {
            return refused(
                "the core module whole, whose items the gate cannot hold to the ABI".to_string(),
            );
        }
        if rest.len() > 1 {
            return refused(format!(
                "an associated item or nested path of the core's `{}`, which the C ABI has none \
                 of",
                rest[0]
            ));
        }
        let Some(text) = self.module_text(module)? else {
            return refused("a core module whose file the gate cannot find".to_string());
        };
        let (why, is_type) = judge_item(&text, &rest[0]);
        let item = match why {
            Some(_) => None,
            None => Some((module.to_string(), rest[0].clone(), is_type)),
        };
        Ok((why, item))
    }

    fn judge(
        &mut self,
        door: &mut Door,
        segs: &[String],
        glob: bool,
        pos: usize,
        shown: &str,
    ) -> Result<Option<Item>, String> {
        let mut segs = segs.to_vec();
        if segs.first().map(String::as_str) == Some("super") {
            if segs.len() < 2 || !self.mods.contains_key(&segs[1]) {
                return Ok(None);
            }
            segs[0] = "crate".to_string();
        }
        let Some(root) = segs.first() else {
            return Ok(None);
        };
        if root != "crate" && !self.deps.contains(root) {
            return Ok(None);
        }
        self.graded += 1;
        let (why, item) = if root == "crate" {
            self.judge_crate(&segs, glob)?
        } else {
            (
                judge_external(&segs, &self.macros).map(str::to_string),
                None,
            )
        };
        let why = match why {
            None if root == "crate" && names_owned_rule(&segs) => {
                self.owned_rule_why(door, &segs[2], pos)?
            }
            why => why,
        };
        if let Some(why) = why {
            self.refuse(door, pos, shown, &why);
            return Ok(None);
        }
        if let Some(item) = &item {
            door.referenced.insert((item.0.clone(), item.1.clone()));
        }
        Ok(item)
    }
}

/// What the library of the doors compiles of the core for itself, as its own crate root says: a door
/// names it freely, for the two libraries hold one each, and each file of it is graded as a door is,
/// so none of it reaches state of the core. No list of names: a module is here because that library
/// compiles it, and one that reads the core past the ABI and the interface is a finding in its file.
#[derive(Default)]
struct Held {
    /// The modules both libraries compile whole, each from one file.
    whole: BTreeSet<String>,
    /// The modules the doors' library writes the root of (`ffi`), with the names it gives them from
    /// a file of the core it compiles there or from its view of the core's C functions.
    helpers: BTreeMap<String, BTreeSet<String>>,
    /// The files of both, by their paths in the tree.
    files: BTreeSet<String>,
}

/// The module of the doors' library that states the core's C surface.
const VIEW_MODULE: &str = "core_view";

/// The modules a build without tests declares at the top of `file`: each name with the file its
/// `#[path]` names, if it has one.
fn linked_modules(file: &SourceFile) -> Result<Vec<(String, Option<String>)>, String> {
    let beside = parent(file.path());
    Ok(file
        .syntax()
        .map_err(|e| e.to_string())?
        .mod_decls()
        .iter()
        .filter(|decl| !decl.test_only && decl.chain.is_empty())
        .map(|decl| {
            let path = decl.path.as_deref();
            (
                decl.name.clone(),
                path.map(|path| normpath(&join(beside, path))),
            )
        })
        .collect())
}

/// The file the core compiles as its root's module `module`: a module of its own, or one of another
/// crate its root names (`use wz_capi_port::lent;`).
fn core_module<'t>(
    tree: &'t Tree,
    src: &Place,
    uses: &[(Vec<String>, Option<String>)],
    module: &str,
) -> Option<&'t SourceFile> {
    module_file(tree, src, module).or_else(|| {
        uses.iter().find_map(|(segs, alias)| match segs.as_slice() {
            [root, name] if name == module && alias.as_deref() == Some(module) => {
                let krate = src.parent().parent().join(&root.replace('_', "-"));
                module_file(tree, &krate.join("src"), module)
            }
            _ => None,
        })
    })
}

/// The leaves of every `use` of `code`.
fn all_uses(code: &str) -> Leaves {
    let statements = USE_STMT.finditer(code);
    statements
        .iter()
        .flat_map(|stmt| use_leaves(stmt.g(1)))
        .collect()
}

/// What the doors' library compiles of the core for itself, read from its crate root. A module of the
/// owned-value rule is left to that rule (`OWNED_VALUE_RULE`), which reads what it reaches; one the
/// core makes of another file than this library does is judged as the core's.
fn held_for_itself(
    tree: &Tree,
    src: &Place,
    doors: &BTreeSet<String>,
    findings: &mut Vec<String>,
) -> Result<Held, String> {
    let ext_src = src.parent().parent().join(EXT_CRATE).join("src");
    let Some(root) = tree.file(&ext_src.join("lib.rs")) else {
        return Err(format!(
            "{}: no crate root of the doors' library, so nothing says what it compiles for itself",
            ext_src.shown
        ));
    };
    let core_uses = match tree.file(&src.join("lib.rs")) {
        Some(file) => all_uses(&linked(file, &code(file)?)?),
        None => Vec::new(),
    };
    let rule = match module_file(tree, src, OWNED_VALUE_RULE.0) {
        Some(file) => reexported_modules(&code(file)?),
        None => Vec::new(),
    };
    let mut held = Held::default();
    let missing = |module: &str, path: &str| {
        format!(
            "{EXT_CRATE}/src compiles `{module}` from {path}, which the tree has no file of: a \
             module that moved is moved there too"
        )
    };
    for (module, path) in linked_modules(root)? {
        if doors.contains(&module) || rule.contains(&module) || module == VIEW_MODULE {
            continue;
        }
        if let Some(path) = path {
            if tree.corpus.file(&path).is_none() {
                findings.push(missing(&module, &path));
            } else if core_module(tree, src, &core_uses, &module).is_some_and(|f| f.path() == path)
            {
                held.whole.insert(module);
                held.files.insert(path);
            }
            continue;
        }
        let Some(file) = module_file(tree, &ext_src, &module) else {
            continue;
        };
        let inner = linked_modules(file)?;
        for (name, path) in &inner {
            match path {
                Some(path) if tree.corpus.file(path).is_some() => {
                    held.files.insert(path.clone());
                }
                Some(path) => findings.push(missing(name, path)),
                None => {}
            }
        }
        let given = |segs: &[String]| match segs {
            [from, _] => inner
                .iter()
                .any(|(name, path)| name == from && path.is_some()),
            [root, view, ..] => root == "crate" && view == VIEW_MODULE,
            _ => false,
        };
        let names = all_uses(&linked(file, &code(file)?)?)
            .into_iter()
            .filter(|(segs, _)| given(segs))
            .filter_map(|(_, alias)| alias);
        held.helpers.entry(module).or_default().extend(names);
    }
    Ok(held)
}

/// The findings of rules 4 to 8 over the pico crate's `src`, and a census.
fn grade_extension(
    tree: &Tree,
    src: &Place,
    deps: &BTreeSet<String>,
    doors: &BTreeSet<String>,
) -> Result<(Vec<String>, String), String> {
    let mut findings: Vec<String> = Vec::new();
    let Some(root) = tree.file(&src.join("lib.rs")) else {
        return Err(format!("{}: no crate root (lib.rs)", src.shown));
    };
    let mods = lib_modules(&code(root)?);
    let mut present: Vec<(&str, &SourceFile)> = Vec::new();
    for door in doors {
        match tree.file(&src.join(&format!("{door}.rs"))) {
            Some(file) => present.push((door, file)),
            None => findings.push(format!(
                "EXTENSION_DOORS names `{door}` and {}/ has no `{door}.rs`: a door that moved or \
                 was renamed is renamed in the list",
                src.name()
            )),
        }
    }
    if present.is_empty() {
        return Err(format!("{}: no extension door file to read", src.shown));
    }
    // A door's own modules, kept under its directory (`<door>/...`), are the door's: compiled only
    // where it is, they are held to the doors' rules and read as no core file.
    let door_of = |file: &SourceFile| -> Option<String> {
        let below = tree.below(src, file);
        let stem = match below.split_once('/') {
            Some((dir, _)) => dir,
            None => below.strip_suffix(".rs")?,
        };
        doors.contains(stem).then(|| stem.to_string())
    };
    let mut parts: Vec<(&str, &SourceFile)> = Vec::new();
    // The rules are of what a library links: a file only a test build compiles is no part of it.
    let dir = src.rel.as_deref().unwrap_or("");
    let test_only = tree
        .corpus
        .test_only_files(dir)
        .map_err(|e| e.to_string())?;
    for file in tree.rust_files(src) {
        if test_only.contains(file.path()) {
            continue;
        }
        if tree.below(src, file).contains('/') {
            if let Some(door) = door_of(file).and_then(|d| doors.get(d.as_str())) {
                parts.push((door.as_str(), file));
            }
        }
    }
    let view = src.parent().parent().join(EXT_CRATE).join(VIEW_FILE);
    let Some(view_file) = tree.file(&view) else {
        return Err(format!(
            "{}: no view of the core for the doors' library, so no type of no size to hold",
            view.shown
        ));
    };
    let no_size: BTreeSet<String> = NO_SIZE_DECL
        .findall(&code(view_file)?)
        .into_iter()
        .collect();
    if no_size.is_empty() {
        return Err(format!(
            "{}: the gate reads no type of no size in the doors' view",
            view.shown
        ));
    }
    let no_size_named = Re::new(
        &format!(
            r"(?<![\w:])(?:(?:crate|super)\s*::\s*{IDENT}\s*::\s*)?({})\b",
            no_size.iter().cloned().collect::<Vec<_>>().join("|")
        ),
        pyre::NONE,
    );
    if module_file(tree, src, EXTENSION_INTERFACE).is_none() {
        findings.push(format!(
            "{}/ has no `{EXTENSION_INTERFACE}.rs`: the doors have no interface",
            src.name()
        ));
    }

    // 7. The direction: the core names no door, comments included.
    let door_path = Re::new(
        &format!(
            r"\b(?:crate|super)\s*::\s*({})\b",
            doors.iter().cloned().collect::<Vec<_>>().join("|")
        ),
        pyre::NONE,
    );
    let core_files: Vec<&SourceFile> = tree
        .rust_files(src)
        .into_iter()
        .filter(|f| door_of(f).is_none() && !test_only.contains(f.path()))
        .collect();
    for file in &core_files {
        let linked = linked(file, text(file)?)?;
        for (i, line) in splitlines(&linked).into_iter().enumerate() {
            if let Some(hit) = door_path.search(line) {
                findings.push(format!(
                    "{}/{}:{} names the extension door `{}`: the core never depends on the \
                     extension layer",
                    src.name(),
                    tree.below(src, file),
                    i + 1,
                    hit.g(1)
                ));
            }
        }
    }

    let held = held_for_itself(tree, src, doors, &mut findings)?;
    let mut codes: Vec<(String, String)> = Vec::new();
    for file in present.iter().chain(&parts).map(|(_, file)| *file) {
        let rel = format!("{}/{}", src.name(), tree.below(src, file));
        codes.push((rel, linked(file, &code(file)?)?));
    }
    for path in &held.files {
        let Some(file) = tree.corpus.file(path) else {
            continue;
        };
        codes.push((path.clone(), linked(file, &code(file)?)?));
    }
    let mut own: BTreeSet<String> = BTreeSet::new();
    for (_, code) in &codes {
        own.extend(own_fields(code));
    }
    let ext_root = (!deps.is_empty()).then(|| {
        let roots: Vec<String> = deps.iter().map(|d| pyre::escape(d)).collect();
        Re::new(
            &format!(r"(?<![\w:])({})\s*::\s*{}", roots.join("|"), *PATH_TAIL),
            pyre::NONE,
        )
    });
    let core_src = src.parent().parent().join(CORE).join("src");
    let mut ext = Ext {
        tree,
        src,
        mods,
        held: &held,
        doors,
        deps,
        macros: exported_macros(tree, &core_src)?,
        texts: RefCell::new(HashMap::new()),
        findings,
        graded: 0,
        rule: RefCell::new(None),
    };
    for (rel, code) in &codes {
        let mut door = Door {
            rel: rel.clone(),
            code,
            referenced: BTreeSet::new(),
        };
        // The name a door binds and what it names, in the order the door first binds it.
        let mut named: Vec<(String, Item)> = Vec::new();
        let mut body = code.as_bytes().to_vec();
        for stmt in USE_STMT.finditer(code) {
            for (segs, alias) in use_leaves(stmt.g(1)) {
                let shown = format!(
                    "{}{}",
                    segs.join("::"),
                    if alias.is_none() { "::*" } else { "" }
                );
                let item = ext.judge(&mut door, &segs, alias.is_none(), stmt.start(), &shown)?;
                if let (Some(item), Some(alias)) = (item, alias) {
                    match named.iter_mut().find(|(a, _)| *a == alias) {
                        Some(slot) => slot.1 = item,
                        None => named.push((alias, item)),
                    }
                }
            }
            for byte in &mut body[stmt.start()..stmt.end()] {
                if *byte != b'\n' {
                    *byte = b' ';
                }
            }
        }
        let body = String::from_utf8(body).expect("a statement blanked whole stays UTF-8");

        // 8. A type the doors' library declares of no size, held by value.
        for hit in no_size_named.finditer(&body) {
            let before = rstrip(chars_before(&body, hit.start(), 64));
            if BEHIND_A_POINTER.search(before).is_some() {
                continue;
            }
            ext.findings.push(format!(
                "{}:{} holds `{}` by value, a type the doors' library declares of no size \
                 ({EXT_CRATE}/{VIEW_FILE}): there a copy holds nothing and a pointer to it points \
                 into the door's own memory, which the core reads as its value; point at it, or \
                 declare it in the view as storage of the core's size, which the core's tests \
                 hold to the core",
                door.rel,
                line_of(code, hit.start()),
                hit.g(1)
            ));
        }

        for hit in CRATE_INLINE.finditer(&body) {
            let segs = path_segments(hit.g(1), hit.g(2));
            let shown = segs.join("::");
            let item = ext.judge(&mut door, &segs, false, hit.start(), &shown)?;
            if let Some(item) = item {
                if item.2 && opens_literal(&body, hit.start(), hit.end()) {
                    ext.literal(&door, &item, hit.start(), &shown)?;
                }
            }
        }
        if let Some(ext_root) = &ext_root {
            for hit in ext_root.finditer(&body) {
                let segs = path_segments(hit.g(1), hit.g(2));
                let shown = segs.join("::");
                ext.judge(&mut door, &segs, false, hit.start(), &shown)?;
            }
        }

        for (alias, item) in &named {
            let escaped = pyre::escape(alias);
            let assoc = Re::new(
                &format!(r"(?<![\w:.]){escaped}\s*::\s*({IDENT})"),
                pyre::NONE,
            );
            for hit in assoc.finditer(&body) {
                let why = format!(
                    "an associated item of the core's `{}`, which the C ABI has none of",
                    item.1
                );
                ext.refuse(&door, hit.start(), &format!("{alias}::{}", hit.g(1)), &why);
            }
            if !item.2 {
                continue;
            }
            let bare = Re::new(&format!(r"(?<![\w:.]){escaped}\b"), pyre::NONE);
            for hit in bare.finditer(&body) {
                if opens_literal(&body, hit.start(), hit.end()) {
                    ext.literal(&door, item, hit.start(), alias)?;
                }
            }
        }

        let mut private: BTreeSet<String> = BTreeSet::new();
        let mut public: BTreeSet<String> = BTreeSet::new();
        for (module, item) in &door.referenced {
            let text = ext.module_text(module)?;
            let fields = text.as_deref().and_then(|text| struct_fields(text, item));
            for (name, is_pub) in fields.unwrap_or_default() {
                if is_pub {
                    public.insert(name);
                } else {
                    private.insert(name);
                }
            }
        }
        let reads = FIELD_READ.finditer(&body);
        for name in private
            .iter()
            .filter(|n| !public.contains(*n) && !own.contains(*n))
        {
            for hit in reads.iter().filter(|hit| hit.g(1) == name.as_str()) {
                ext.refuse(
                    &door,
                    hit.start(),
                    &format!(".{name}"),
                    "a field private to a core type the door names (copy the struct as C does, \
                     or ask the interface)",
                );
            }
        }
    }

    let census = format!(
        "{} extension door(s) and {} file(s) the doors' library compiles for itself read, {} \
         path(s) into the stack graded, {} core file(s) read for the direction, {} type(s) of no \
         size in the doors' view",
        present.len(),
        held.files.len(),
        ext.graded,
        core_files.len(),
        no_size.len()
    );
    Ok((ext.findings, census))
}

/// The segments of a matched path: its root and its tail, each stripped.
fn path_segments(root: &str, tail: &str) -> Vec<String> {
    std::iter::once(root.to_string())
        .chain(tail.split("::").map(|s| strip(s).to_string()))
        .collect()
}

/// The pico crate's `src` and the identifiers of the dependencies its library links.
fn pico_crate(meta: &Value, tree: &Tree) -> Result<(Place, BTreeSet<String>), String> {
    let pkgs = members(meta);
    let Some(pkg) = pkgs.get(PICO) else {
        return Err(format!("{PICO} is not a workspace member"));
    };
    let deps = dependencies(pkg)
        .iter()
        .filter(|dep| truthy(dep, "kind").unwrap_or("normal") == "normal")
        .map(|dep| {
            truthy(dep, "rename")
                .or_else(|| str_of(dep, "name"))
                .unwrap_or("")
                .replace('-', "_")
        })
        .collect();
    let dir = tree.manifest_dir(str_of(pkg, "manifest_path").unwrap_or(""));
    Ok((dir.join("src"), deps))
}

/// The findings of every rule over the tree, and the census.
fn graded(cx: &Context) -> Result<(Vec<String>, String), String> {
    let corpus = cx.corpus().map_err(|e| e.to_string())?;
    let run = cargo_workspaces::metadata(corpus, "crates")?;
    let meta = run.json()?;
    let mut roots = vec![cx.root().to_string_lossy().into_owned()];
    if let Ok(canonical) = cx.tracer().outside(LOCATION).canonicalize(cx.root()) {
        roots.push(canonical.to_string_lossy().into_owned());
    }
    let tree = Tree { corpus, roots };
    let (mut findings, census) = grade(meta, &IN_CORE, &tree)?;
    let (src, deps) = pico_crate(meta, &tree)?;
    let doors: BTreeSet<String> = EXTENSION_DOORS.iter().map(|d| d.to_string()).collect();
    let (more, more_census) = grade_extension(&tree, &src, &deps, &doors)?;
    findings.extend(more);
    Ok((findings, format!("{census}; {more_census}")))
}

fn check(cx: &Context) -> Report {
    let mut report = Report::default();
    match graded(cx) {
        Err(e) => {
            report.code = 1;
            report.err(format!("layer-direction: FAIL -- cannot grade: {e}"));
        }
        Ok((findings, census)) if !findings.is_empty() => {
            report.code = 1;
            report.err("layer-direction: FAIL");
            for f in &findings {
                report.err(format!("  - {f}"));
            }
            report.err(format!("layer-direction: {census}"));
        }
        Ok((_, census)) => report.out(format!("layer-direction: OK -- {census}")),
    }
    report
}

/// The gate.
pub struct LayerDirection;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &LayerDirection;

impl Gate for LayerDirection {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify layer_direction_gate")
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
        check(cx)
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match argv {
            [mode] if mode == "--check" => self.check(cx),
            [mode] if mode == "--selftest" => self.selftest(cx),
            _ => {
                let mut report = Report {
                    code: 2,
                    ..Report::default()
                };
                report.err(
                    "usage: wz-verify layer_direction_gate --check | --selftest (a mode is required; \
                     there is no default)",
                );
                report
            }
        }
    }
}

// ---- The selftest's fixtures ------------------------------------------------------------------

/// The root a fixture's manifests name.
const FIXTURE_ROOT: &str = "/fixture-root";

fn dep(name: &str, kind: Option<&str>, target: Option<&str>) -> Value {
    serde_json::json!({"name": name, "kind": kind, "target": target})
}

/// The arguments of the script's `_fixture`.
struct Fixture {
    core_modules: Vec<&'static str>,
    core_deps: Vec<Value>,
    upper: Vec<(&'static str, Vec<Value>)>,
    core_line: &'static str,
    platform_deps: Vec<Value>,
    /// (a crate of `BELOW_CORE` that is not the platform, its dependencies); none for one not named.
    below_deps: Vec<(&'static str, Vec<Value>)>,
    /// (the directory of a manifest, its text).
    manifests: Vec<(&'static str, &'static str)>,
}

impl Default for Fixture {
    fn default() -> Self {
        Fixture {
            core_modules: vec!["storage_manager", "extauth", "auth_dispatch"],
            core_deps: Vec::new(),
            upper: Vec::new(),
            core_line: "",
            platform_deps: vec![dep("wz-host-sync", None, None)],
            below_deps: Vec::new(),
            manifests: vec![(CORE, "[package]\nname = \"wz-session-core\"\n")],
        }
    }
}

impl Fixture {
    /// The core's source tree and the metadata a workspace of it reads as.
    fn build(&self) -> (Corpus, Value) {
        let mut files: Vec<(String, String)> = vec![(
            format!("{CORE}/src/lib.rs"),
            format!("pub fn f() {{}}\n{}", self.core_line),
        )];
        for stem in &self.core_modules {
            files.push((format!("{CORE}/src/{stem}.rs"), "\n".to_string()));
        }
        for (dir, text) in &self.manifests {
            files.push((format!("{dir}/Cargo.toml"), text.to_string()));
        }
        let package = |name: &str, deps: &[Value]| {
            serde_json::json!({
                "name": name,
                "id": name,
                "manifest_path": format!("{FIXTURE_ROOT}/{name}/Cargo.toml"),
                "dependencies": deps,
            })
        };
        let mut packages = vec![package(CORE, &self.core_deps)];
        // Every crate of `BELOW_CORE`, every member its rows allow and the test fixtures, so the
        // fixture follows the tables.
        let below: BTreeSet<&str> = BELOW_CORE
            .iter()
            .flat_map(|(name, allowed)| std::iter::once(*name).chain(allowed.iter().copied()))
            .chain(TEST_FIXTURES)
            .collect();
        for name in below {
            if name == "wz-platform" {
                packages.push(package(name, &self.platform_deps));
            } else {
                let stated = self.below_deps.iter().find(|(below, _)| *below == name);
                packages.push(package(name, stated.map_or(&[][..], |(_, deps)| deps)));
            }
        }
        for (name, deps) in &self.upper {
            packages.push(package(name, deps));
        }
        let ids: Vec<Value> = packages.iter().map(|p| p["id"].clone()).collect();
        (
            Corpus::in_memory(files),
            serde_json::json!({"packages": packages, "workspace_members": ids}),
        )
    }
}

fn fixture_tree(corpus: &Corpus) -> Tree<'_> {
    Tree {
        corpus,
        roots: vec![FIXTURE_ROOT.to_string()],
    }
}

/// (name, fixture, should fail, substring a finding carries): the graph and source rows.
fn rows() -> Vec<(&'static str, Fixture, bool, &'static str)> {
    let core = |modules: &[&'static str]| Fixture {
        core_modules: modules.to_vec(),
        ..Fixture::default()
    };
    let core_deps = |deps: Vec<Value>| Fixture {
        core_deps: deps,
        ..Fixture::default()
    };
    let upper = |upper: Vec<(&'static str, Vec<Value>)>| Fixture {
        upper,
        ..Fixture::default()
    };
    let line = |core_line: &'static str| Fixture {
        core_line,
        ..Fixture::default()
    };
    let platform = |deps: Vec<Value>, upper: Vec<(&'static str, Vec<Value>)>| Fixture {
        platform_deps: deps,
        upper,
        ..Fixture::default()
    };
    let below = |name: &'static str, deps: Vec<Value>| Fixture {
        below_deps: vec![(name, deps)],
        ..Fixture::default()
    };
    let manifest = |dir: &'static str, text: &'static str| Fixture {
        manifests: vec![(dir, text)],
        ..Fixture::default()
    };
    let d = |name: &str| dep(name, None, None);
    vec![
        ("agrees", Fixture::default(), false, ""),
        (
            "the heap on the ownership kernel",
            below("wz-heap", vec![d("wz-own"), d("wz-runtime-core")]),
            false,
            "",
        ),
        (
            "the ownership kernel on a member",
            below("wz-own", vec![d("wz-host-sync")]),
            true,
            "wz-own has a normal dependency on wz-host-sync",
        ),
        (
            "a new server module in core",
            core(&["storage_manager", "storage_new", "extauth"]),
            true,
            "storage_new is a server-layer module",
        ),
        (
            "an admin module by its bare prefix",
            core(&["storage_manager", "adminspace"]),
            true,
            "adminspace is a server-layer module",
        ),
        (
            "an auth method beside the handshake",
            core(&["storage_manager", "extauth_pubkey", "extauth"]),
            true,
            "extauth_pubkey is a server-layer module",
        ),
        (
            "a listed module that moved",
            core(&["extauth"]),
            true,
            "delete its name from IN_CORE",
        ),
        (
            "the core depends on an upper crate",
            core_deps(vec![d("wz-auth")]),
            true,
            "normal dependency on wz-auth",
        ),
        (
            "a dev edge from the core",
            core_deps(vec![dep("wz-storage", Some("dev"), None)]),
            true,
            "dev dependency on wz-storage",
        ),
        (
            "a target edge from the core",
            core_deps(vec![dep("wz-admin", Some("build"), Some("cfg(unix)"))]),
            true,
            "build (cfg(unix)) dependency on wz-admin",
        ),
        (
            "an upper crate built on the core",
            upper(vec![("wz-auth", vec![d(CORE)])]),
            false,
            "",
        ),
        (
            "an upper crate not built on the core",
            upper(vec![("wz-auth", vec![])]),
            true,
            "no normal dependency on",
        ),
        (
            "an upper crate that reaches the core only in its tests",
            upper(vec![("wz-auth", vec![dep(CORE, Some("dev"), None)])]),
            true,
            "no normal dependency on",
        ),
        (
            "the core names an upper path",
            line("use wz_storage::Volume;\n"),
            true,
            "names an upper crate's path",
        ),
        (
            "the core names an upper crate by extern",
            line("extern crate wz_admin;\n"),
            true,
            "names an upper crate's path",
        ),
        (
            "the core depends on the application frame",
            core_deps(vec![dep("wz-app-frame", Some("dev"), None)]),
            true,
            "dev dependency on wz-app-frame",
        ),
        (
            "the core names the application frame's path",
            line("use wz_app_frame::e2e_crc::Crc;\n"),
            true,
            "names an upper crate's path",
        ),
        (
            "the application frame built on the core",
            upper(vec![("wz-app-frame", vec![d(CORE)])]),
            false,
            "",
        ),
        (
            "the application frame not built on the core",
            upper(vec![("wz-app-frame", vec![])]),
            true,
            "no normal dependency on",
        ),
        (
            "the core names the schema readers' path",
            line("use wz_app_schema::json_doc::Pointer;\n"),
            true,
            "names an upper crate's path",
        ),
        (
            "the schema readers built on the core",
            upper(vec![("wz-app-schema", vec![d(CORE)])]),
            false,
            "",
        ),
        (
            "the schema readers not built on the core",
            upper(vec![("wz-app-schema", vec![])]),
            true,
            "no normal dependency on",
        ),
        (
            "prose that names a crate is not a path",
            line("// moved to the wz-auth crate (wz_auth)\n"),
            false,
            "",
        ),
        (
            "the platform built on the core",
            platform(vec![d("wz-host-sync"), d(CORE)], vec![]),
            true,
            "wz-platform has a normal dependency on wz-session-core",
        ),
        (
            "the platform reaches the engine port in its tests",
            platform(
                vec![dep("wz-capi-port", Some("dev"), None)],
                vec![("wz-capi-port", vec![])],
            ),
            true,
            "wz-platform has a dev dependency on wz-capi-port",
        ),
        (
            "the platform uses the host fixtures in its tests",
            platform(
                vec![
                    d("wz-host-sync"),
                    dep("wz-host-test-support", Some("dev"), None),
                ],
                vec![],
            ),
            false,
            "",
        ),
        (
            "the platform's tests end the process a panic is off its tests in",
            platform(
                vec![d("wz-host-sync"), dep("wz-test-panics", Some("dev"), None)],
                vec![],
            ),
            false,
            "",
        ),
        (
            "the host fixtures name another of the fixtures",
            upper(vec![(
                "wz-host-test-support",
                vec![dep("wz-test-panics", Some("dev"), None)],
            )]),
            false,
            "",
        ),
        (
            "the platform is built on the host fixtures",
            platform(vec![d("wz-host-test-support")], vec![]),
            true,
            "wz-platform has a normal dependency on wz-host-test-support",
        ),
        (
            "the host fixtures name a member",
            upper(vec![("wz-host-test-support", vec![d(CORE)])]),
            true,
            "wz-host-test-support has a normal dependency on wz-session-core",
        ),
        (
            "the platform reaches an upper crate on one target",
            platform(
                vec![dep("wz-auth", Some("build"), Some("cfg(unix)"))],
                vec![("wz-auth", vec![d(CORE)])],
            ),
            true,
            "build (cfg(unix)) dependency on wz-auth",
        ),
        (
            "a crate outside the workspace is not the platform's edge",
            platform(vec![d("wz-host-sync"), d("critical-section")], vec![]),
            false,
            "",
        ),
        (
            "a crate's tests are built on a fuzz package",
            manifest(
                "wz-capi-coop",
                "[target.'cfg(unix)'.dev-dependencies]\nx = { path = \"../wz-fuzz/shared\" }\n",
            ),
            true,
            "wz-capi-coop/Cargo.toml names ../wz-fuzz/shared, a path of the fuzz workspace",
        ),
        (
            "a test target of a crate lies in the fuzz workspace",
            manifest(
                "wz-capi-coop",
                "[[test]]\nname = \"t\"\npath = \"tests/../../wz-fuzz/t.rs\"\n",
            ),
            true,
            "a path of the fuzz workspace",
        ),
        (
            "a fuzz package is built on another and on a crate",
            Fixture {
                manifests: vec![
                    (CORE, "[package]\nname = \"wz-session-core\"\n"),
                    (
                        "wz-fuzz/targets",
                        "[dependencies]\na = { path = \"../shared\" }\n\
                         b = { path = \"../../wz-session-core\" }\n",
                    ),
                ],
                ..Fixture::default()
            },
            false,
            "",
        ),
        (
            "a crate whose name the workspace's begins is none of it",
            manifest(
                "wz-capi-coop",
                "[dependencies]\nx = { path = \"../wz-fuzz-free\" }\n",
            ),
            false,
            "",
        ),
    ]
}

/// A spoiling of the fixture's metadata.
type Spoil = fn(&mut Value);

/// (name, spoiling, substring the refusal carries): a population of zero is refused.
fn zero_rows() -> [(&'static str, Spoil, &'static str); 4] {
    [
        (
            "no workspace member",
            |m| m["workspace_members"] = serde_json::json!([]),
            "no member package",
        ),
        (
            "the core is not a member",
            |m| m["workspace_members"] = serde_json::json!(["other"]),
            "no member package",
        ),
        (
            "the core is missing among members",
            |m| {
                if let Some(packages) = m["packages"].as_array_mut() {
                    packages.push(serde_json::json!({"name": "other", "id": "other"}));
                }
                m["workspace_members"] = serde_json::json!(["other"]);
            },
            "not a workspace member",
        ),
        (
            "the platform is missing among members",
            |m| {
                if let Some(ids) = m["workspace_members"].as_array_mut() {
                    ids.retain(|id| id != "wz-platform");
                }
            },
            "wz-platform is not a workspace member",
        ),
    ]
}

/// Whether a row held: refused exactly when it should be, with a finding that carries its needle.
fn row_held(findings: &[String], should_fail: bool, needle: &str) -> bool {
    let failed = !findings.is_empty();
    failed == should_fail && (!should_fail || findings.iter().any(|f| f.contains(needle)))
}

fn row_line(report: &mut Report, ok: bool, name: &str, verdict: &str) {
    report.out(format!(
        "  selftest {} {name}: {verdict}",
        if ok { "ok  " } else { "BAD " }
    ));
}

/// The graph and source rows, run: how many did not hold.
fn graph_rows(report: &mut Report) -> usize {
    let listed = ["storage_manager"];
    let mut bad = 0;
    for (name, fixture, should_fail, needle) in rows() {
        let (corpus, meta) = fixture.build();
        let findings = match grade(&meta, &listed, &fixture_tree(&corpus)) {
            Ok((findings, _)) => findings,
            Err(e) => vec![format!("cannot grade: {e}")],
        };
        let ok = row_held(&findings, should_fail, needle);
        row_line(
            report,
            ok,
            name,
            if findings.is_empty() {
                "accepted"
            } else {
                "refused"
            },
        );
        if !ok {
            bad += 1;
            for f in &findings {
                report.err(format!("      {f}"));
            }
        }
    }
    for (name, spoil, needle) in zero_rows() {
        let (corpus, mut meta) = Fixture::default().build();
        spoil(&mut meta);
        let ok = match grade(&meta, &listed, &fixture_tree(&corpus)) {
            Ok(_) => false,
            Err(e) => e.contains(needle),
        };
        row_line(report, ok, name, "refused");
        if !ok {
            bad += 1;
        }
    }
    bad
}

/// A core of the pico crate in miniature: an item of each visibility and kind the rules tell
/// apart.
const EXT_CORE: [(&str, &str); 13] = [
    (
        "abi.rs",
        concat!(
            "pub struct z_owned_string_t {\n",
            "    pub(crate) handle: *mut u8,\n",
            "    pub(crate) _pad: [*mut u8; 3],\n",
            "}\n",
            "pub struct z_id_t {\n",
            "    pub id: [u8; 16],\n",
            "}\n",
            "macro_rules! handle {\n",
            "    ($owned:ident) => {\n",
            "        pub struct $owned {\n",
            "            pub(crate) handle: *mut u8,\n",
            "        }\n",
            "    };\n",
            "}\n",
            "handle!(z_owned_bytes_t);\n",
            "pub(crate) struct TypeFacts {\n",
            "    size: u16,\n",
            "}\n",
            "impl TypeFacts {\n",
            "    pub(crate) const fn of(size: usize) -> Self {\n",
            "        Self { size: size as u16 }\n",
            "    }\n",
            "    pub(crate) const fn of_entity(size: usize) -> Self {\n",
            "        let _ = crate::session::session_handle;\n",
            "        Self::of(size)\n",
            "    }\n",
            "}\n",
            "pub(crate) unsafe fn obj_drop(obj: *mut u8, facts: TypeFacts) {\n",
            "    let _ = obj_retire(obj, facts);\n",
            "}\n",
            "pub(crate) unsafe fn obj_retire(obj: *mut u8, facts: TypeFacts) -> crate::result::ZResult {\n",
            "    crate::result::Z_OK\n",
            "}\n",
            "macro_rules! owned_row {\n",
            "    (drop $Owned:ty, $door:path) => {\n",
            "        const _: () = { let _ = $crate::owned_rows::Door::Drop; };\n",
            "    };\n",
            "}\n",
            "macro_rules! impl_type_facts {\n",
            "    ($Owned:ty, entity) => {\n",
            "        impl $Owned {\n",
            "            pub(crate) const fn facts() -> $crate::abi::TypeFacts {\n",
            "                $crate::abi::TypeFacts::of_entity(::core::mem::size_of::<$Owned>())\n",
            "            }\n",
            "        }\n",
            "    };\n",
            "    ($Owned:ty, $drop:expr) => {\n",
            "        impl $Owned {\n",
            "            pub(crate) const fn facts() -> $crate::abi::TypeFacts {\n",
            "                $crate::abi::TypeFacts::of(::core::mem::size_of::<$Owned>())\n",
            "            }\n",
            "        }\n",
            "    };\n",
            "}\n",
        ),
    ),
    (
        "session.rs",
        concat!(
            "pub struct z_loaned_session_t {\n",
            "    pub(crate) _val: *mut u8,\n",
            "    pub(crate) _cnt: *mut u8,\n",
            "}\n",
            "pub(crate) unsafe fn session_handle(zs: *const z_loaned_session_t) -> Option<u8> {\n",
            "    None\n",
            "}\n",
            "pub unsafe fn session_state(zs: *const z_loaned_session_t) -> Option<u8> {\n",
            "    None\n",
            "}\n",
            "#[no_mangle]\n",
            "pub unsafe extern \"C\" fn z_session_loan(obj: *const u8) -> *const z_loaned_session_t {\n",
            "    obj.cast()\n",
            "}\n",
        ),
    ),
    ("session_ext.rs", "pub(crate) struct PicoSessionExt;\n"),
    (
        "ffi.rs",
        "pub(crate) fn guarded() {}\npub(crate) struct InCallback;\n",
    ),
    (
        "result.rs",
        "pub type ZResult = i8;\npub const Z_OK: ZResult = 0;\n",
    ),
    (
        "bytes.rs",
        concat!(
            "pub(crate) unsafe fn store_owned_string() {}\n",
            "#[no_mangle]\n",
            "pub unsafe extern \"C\" fn z_string_copy_from_substr() {}\n",
        ),
    ),
    (
        "ext_interface.rs",
        concat!(
            "pub struct zext_session_facts_t {\n",
            "    pub closed: u8,\n",
            "}\n",
            "fn holds() -> bool {\n",
            "    true\n",
            "}\n",
            "#[no_mangle]\n",
            "pub unsafe extern \"C\" fn zext_interface_version() {}\n",
        ),
    ),
    (
        "lib.rs",
        concat!(
            "mod prelude {}\npub mod abi;\npub mod bytes;\npub mod ext_interface;\nmod ffi;\n",
            "pub mod result;\npub mod session;\nmod session_ext;\nmod e2e;\npub mod e2e_sender;\n",
            "mod refusal_slot;\npub mod report;\nmod headers;\nuse wz_capi_port::lent;\n",
        ),
    ),
    ("e2e.rs", "pub(crate) fn locked() {}\n"),
    (
        "refusal_slot.rs",
        "use crate::bytes::z_string_copy_from_substr;\npub(crate) fn told() {}\n",
    ),
    (
        "report.rs",
        "pub use shape::*;\nmod shape;\npub(crate) fn taken() {}\n",
    ),
    ("report/shape.rs", "pub struct zext_report_t;\n"),
    (
        "ffi/boundary.rs",
        "use crate::result::ZResult;\npub(crate) fn guarded() {}\n",
    ),
];

/// The library of the doors in miniature, and the port file both libraries compile: each by its path
/// from the core's `src`.
const EXT_LIBRARY: [(&str, &str); 3] = [
    (
        "../../wz-capi-pico-ext/src/lib.rs",
        concat!(
            "#[path = \"../../wz-capi-pico/src/result.rs\"]\npub mod result;\n",
            "#[path = \"../../wz-capi-pico/src/refusal_slot.rs\"]\nmod refusal_slot;\n",
            "#[path = \"../../wz-capi-port/src/lent.rs\"]\nmod lent;\n",
            "#[path = \"../../wz-capi-pico/src/report/shape.rs\"]\npub mod report;\n",
            "#[cfg(test)]\n#[path = \"../../wz-capi-pico/src/headers.rs\"]\nmod headers;\n",
            "mod ffi;\npub mod core_view;\n",
            "#[path = \"../../wz-capi-pico/src/e2e.rs\"]\nmod e2e;\n",
        ),
    ),
    (
        "../../wz-capi-pico-ext/src/ffi.rs",
        concat!(
            "#[path = \"../../wz-capi-pico/src/ffi/boundary.rs\"]\nmod boundary;\n",
            "pub(crate) use crate::core_view::told::step;\n",
            "pub(crate) use boundary::guarded;\n",
        ),
    ),
    ("../../wz-capi-port/src/lent.rs", "pub struct Lent;\n"),
];

/// The session core in miniature: a library module with the macro it exports, and a module that is
/// none with its own.
const EXT_SESSION_CORE: [(&str, &str); 2] = [
    (
        "text_out.rs",
        "#[cfg(feature = \"alloc\")]\n#[macro_export]\nmacro_rules! sentence {\n    () => {};\n}\n",
    ),
    (
        "diag.rs",
        "#[macro_export]\nmacro_rules! diag_warn {\n    () => {};\n}\n",
    ),
];

const EXT_DOORS: [&str; 2] = ["e2e", "e2e_sender"];
const EXT_DEPS: [&str; 7] = [
    "wz_app_frame",
    "wz_session_core",
    "wz_capi_port",
    "wz_heap",
    "wz_own",
    "wz_platform",
    "wz_runtime_core",
];

/// A door that names the core as the rules allow.
const EXT_CLEAN: &str = r#"//! `crate::session::session_handle` in prose is no reach.
use core::ffi::c_void;
use wz_app_frame::e2e_frame::Values;
use wz_session_core::caps::E2E_SENDER_SLOTS;
use wz_session_core::replay_publisher::{Dispatch, ReplayPublisher};
use crate::abi::{z_id_t, z_owned_bytes_t, z_owned_string_t};
use crate::bytes::z_string_copy_from_substr;
use crate::e2e::locked;
use crate::ext_interface::{zext_interface_version, zext_session_facts_t};
use crate::ffi::guarded;
use crate::result::{ZResult, Z_OK};
use crate::session::{z_loaned_session_t, z_session_loan};

struct Own {
    handle: u8,
}

fn own(o: &Own) -> u8 {
    o.handle
}

unsafe fn drop_own(o: *mut u8) {
    crate::abi::owned_row!(drop Own, drop_own);
    crate::abi::obj_drop(o, <Own>::facts());
}

crate::abi::impl_type_facts!(Own, None);

fn id() -> z_id_t {
    let text = "crate::session::session_handle(s)";
    let facts = zext_session_facts_t { closed: 0 };
    let id = z_id_t { id: [0; 16] };
    if Z_OK == 0 {
    }
    id
}
"#;

/// The doors' library's view in miniature.
const EXT_VIEW: &str = r"pub mod pubsub {
    /// A loaned publisher, only pointed at.
    #[repr(C)]
    pub struct z_loaned_publisher_t {
        _opaque: [u8; 0],
    }
}
pub mod session {
    /// A loaned session, two words of the core's.
    #[repr(C)]
    pub struct z_loaned_session_t {
        _opaque: [*mut core::ffi::c_void; 2],
    }
}
";

/// The fixture crate's `src`, its door `e2e_sender` the clean one and `door`, the core files
/// replaced or removed as `core` says, and the doors' view beside it.
fn extension_fixture(door: &str, core: &[(&str, Option<&str>)], view: Option<&str>) -> Corpus {
    let mut files: Vec<(String, Option<String>)> = EXT_CORE
        .iter()
        .chain(&EXT_LIBRARY)
        .map(|(name, text)| (name.to_string(), Some(text.to_string())))
        .collect();
    files.push((
        "e2e_sender.rs".to_string(),
        Some(format!("{EXT_CLEAN}{door}")),
    ));
    for (name, text) in core {
        let text = text.map(str::to_string);
        match files.iter_mut().find(|(n, _)| n == name) {
            Some(slot) => slot.1 = text,
            None => files.push((name.to_string(), text)),
        }
    }
    let mut out: Vec<(String, String)> = files
        .into_iter()
        .filter_map(|(name, text)| text.map(|text| (normpath(&format!("{PICO}/src/{name}")), text)))
        .collect();
    for (name, text) in EXT_SESSION_CORE {
        out.push((format!("{CORE}/src/{name}"), text.to_string()));
    }
    if let Some(view) = view {
        out.push((format!("{EXT_CRATE}/{VIEW_FILE}"), view.to_string()));
    }
    Corpus::in_memory(out)
}

fn fixture_src() -> Place {
    Place {
        shown: format!("{FIXTURE_ROOT}/{PICO}/src"),
        rel: Some(format!("{PICO}/src")),
    }
}

fn grade_fixture(corpus: &Corpus, doors: &[&str]) -> Result<(Vec<String>, String), String> {
    let deps: BTreeSet<String> = EXT_DEPS.iter().map(|d| d.to_string()).collect();
    let doors: BTreeSet<String> = doors.iter().map(|d| d.to_string()).collect();
    grade_extension(&fixture_tree(corpus), &fixture_src(), &deps, &doors)
}

/// One row of rules 4 to 8: (name, door text, core files, doors, should fail, needle).
type ExtRow = (
    &'static str,
    &'static str,
    Vec<(&'static str, Option<String>)>,
    Vec<&'static str>,
    bool,
    &'static str,
);

fn extension_rows() -> Vec<ExtRow> {
    let session_names_a_door = format!("{}use crate::e2e_sender::thing;\n", EXT_CORE[1].1);
    let session_tests_name_a_door = format!(
        "{}#[cfg(test)]\nmod tests {{\n    use crate::e2e_sender::thing;\n}}\n",
        EXT_CORE[1].1
    );
    let interface_names_a_door = format!("{}// read by crate::e2e\n", EXT_CORE[6].1);
    let facts_hold_state = EXT_CORE[0].1.replace(
        "    size: u16,",
        "    size: crate::session::z_loaned_session_t,",
    );
    let doors = || EXT_DOORS.to_vec();
    let refused = |name, door, needle| -> ExtRow { (name, door, vec![], doors(), true, needle) };
    // The rule's items moved to a module the ABI re-exports whole, named through the ABI still.
    let (abi_names, rule_items) = EXT_CORE[0].1.split_at(
        EXT_CORE[0]
            .1
            .find("pub(crate) struct TypeFacts")
            .unwrap_or(0),
    );
    let rule_moved = || {
        vec![
            (
                "abi.rs",
                Some(format!("{abi_names}pub(crate) use crate::owned_rule::*;\n")),
            ),
            ("owned_rule.rs", Some(rule_items.to_string())),
            (
                "lib.rs",
                Some(format!("{}mod owned_rule;\n", EXT_CORE[7].1)),
            ),
        ]
    };
    vec![
        (
            "a door that keeps to the ABI and the interface",
            "",
            vec![],
            doors(),
            false,
            "",
        ),
        refused(
            "a restricted function of the core",
            "use crate::session::session_handle;\n",
            "`pub(crate)` to the core",
        ),
        refused(
            "a Rust function of the core",
            "use crate::session::session_state;\n",
            "a Rust function of the core",
        ),
        refused(
            "a private module of the core",
            "use crate::session_ext::PicoSessionExt;\n",
            "a private module of the core",
        ),
        refused(
            "a stateful item beside the boundary helpers",
            "use crate::ffi::InCallback;\n",
            "boundary helpers",
        ),
        refused(
            "a body of the owned-value rule's module that is not the rule",
            "use crate::abi::obj_retire;\n",
            "`pub(crate)` to the core",
        ),
        refused(
            "the arm of the owned-value rule that reaches state of the core",
            "crate::abi::impl_type_facts!(Other, entity);\n",
            "reaches `crate::session` through `of_entity`",
        ),
        refused(
            "a macro of the owned-value rule named whole, every arm of it read",
            "use crate::abi::impl_type_facts;\n",
            "reaches `crate::session` through `of_entity`",
        ),
        (
            "an owned-value rule declared in a module the ABI re-exports whole",
            "",
            rule_moved(),
            doors(),
            false,
            "",
        ),
        (
            "the arm of a re-exported rule that reaches state of the core",
            "crate::abi::impl_type_facts!(Other, entity);\n",
            rule_moved(),
            doors(),
            true,
            "reaches `crate::session` through `of_entity`",
        ),
        (
            "an owned-value rule whose facts hold state of the core",
            "",
            vec![("abi.rs", Some(facts_hold_state))],
            doors(),
            true,
            "reaches `crate::session` through `TypeFacts`",
        ),
        (
            "a boundary helper the doors' library has of the core's C functions",
            "use crate::ffi::step;\n",
            vec![],
            doors(),
            false,
            "",
        ),
        (
            "a boundary helper the doors' library takes from neither",
            "use crate::ffi::InCallback;\n",
            vec![(
                "../../wz-capi-pico-ext/src/ffi.rs",
                Some(format!(
                    "{}pub(crate) use crate::held::InCallback;\n",
                    EXT_LIBRARY[1].1
                )),
            )],
            doors(),
            true,
            "boundary helpers",
        ),
        (
            "a boundary helper that reads state of the core",
            "",
            vec![(
                "ffi/boundary.rs",
                Some(
                    "use crate::session::session_handle;\npub(crate) fn guarded() {}\n".to_string(),
                ),
            )],
            doors(),
            true,
            "ffi/boundary.rs:1 names `crate::session::session_handle`",
        ),
        refused(
            "an inline path to a restricted helper",
            "fn f() {\n    unsafe { crate::bytes::store_owned_string() }\n}\n",
            "`pub(crate)` to the core",
        ),
        refused(
            "a super path to a restricted helper",
            "use super::session::session_handle;\n",
            "`pub(crate)` to the core",
        ),
        refused(
            "a glob of a core module",
            "use crate::session::*;\n",
            "a glob",
        ),
        refused(
            "a core module whole",
            "use crate::session;\n",
            "module whole",
        ),
        refused(
            "a root name that is no C name",
            "fn g() {\n    let _ = crate::keyexpr_str;\n}\n",
            "no module of the crate root",
        ),
        refused(
            "the engine port",
            "use wz_capi_port::observation::events;\n",
            "a crate of the core's own",
        ),
        (
            "the crates below the core",
            concat!(
                "use wz_heap::{heap_box, kept::Shared};\nuse wz_own::Under;\n",
                "fn b() {\n    wz_platform::os::yield_now();\n}\n",
            ),
            vec![],
            doors(),
            false,
            "",
        ),
        refused(
            "a crate a row below the core allows, with no row of its own",
            "use wz_runtime_core::runtime::Runtime;\n",
            "a crate of the core's own",
        ),
        refused(
            "a form of the heap by the core's name of it",
            "use wz_session_core::bounded::heap_box;\n",
            "not one of the library modules",
        ),
        (
            "a macro of a library module, at the core's root",
            "fn c() {\n    wz_session_core::sentence!();\n}\n",
            vec![],
            doors(),
            false,
            "",
        ),
        refused(
            "a macro of a module that is no library",
            "fn d() {\n    wz_session_core::diag_warn!();\n}\n",
            "not one of the library modules",
        ),
        (
            "a module each library compiles for itself",
            "use crate::refusal_slot::told;\n",
            vec![],
            doors(),
            false,
            "",
        ),
        (
            "a module each library compiles for itself that reads state of the core",
            "use crate::refusal_slot::told;\n",
            vec![(
                "refusal_slot.rs",
                Some("use crate::session::session_handle;\npub(crate) fn told() {}\n".to_string()),
            )],
            doors(),
            true,
            "refusal_slot.rs:1 names `crate::session::session_handle`",
        ),
        (
            "a module of the port each library compiles for itself",
            "use crate::lent::Lent;\n",
            vec![],
            doors(),
            false,
            "",
        ),
        (
            "a module only the core compiles",
            "use crate::refusal_slot::told;\n",
            vec![(
                "../../wz-capi-pico-ext/src/lib.rs",
                Some(
                    EXT_LIBRARY[0]
                        .1
                        .replace("mod refusal_slot;", "mod other_slot;"),
                ),
            )],
            doors(),
            true,
            "a private module of the core",
        ),
        refused(
            "a module the doors' library compiles for its tests alone",
            "use crate::headers::include;\n",
            "a private module of the core",
        ),
        refused(
            "the core's own item beside the part of a module the doors' library compiles",
            "use crate::report::taken;\n",
            "the core",
        ),
        (
            "a module the doors' library compiles from no file",
            "",
            vec![("refusal_slot.rs", None)],
            doors(),
            true,
            "compiles `refusal_slot` from wz-capi-pico/src/refusal_slot.rs",
        ),
        refused(
            "a limit of the core",
            "fn h() -> usize {\n    wz_session_core::caps::QUERIER_MAX_PENDING_QUERIES\n}\n",
            "a build limit",
        ),
        refused(
            "a session-core module that is no library",
            "use wz_session_core::session::Session;\n",
            "not one of the library modules",
        ),
        refused(
            "an associated item of an imported core type",
            "fn n() {\n    let _ = z_owned_string_t::null_value();\n}\n",
            "an associated item of the core's",
        ),
        refused(
            "an associated item through a path",
            "fn p() {\n    let _ = crate::abi::z_owned_string_t::null_value();\n}\n",
            "an associated item or nested path",
        ),
        refused(
            "an associated item through a renamed import",
            "use crate::abi::z_owned_string_t as S;\nfn q() {\n    let _ = S::null_value();\n}\n",
            "an associated item of the core's",
        ),
        refused(
            "a literal of a core type with fields of its own",
            "fn r() {\n    let _ = z_loaned_session_t { _val: 0 as _, _cnt: 0 as _ };\n}\n",
            "whose field `_val` is the core's own",
        ),
        refused(
            "a literal of a type a macro declares",
            "fn s() {\n    let _ = z_owned_bytes_t { handle: 0 as _ };\n}\n",
            "fields the gate cannot read",
        ),
        refused(
            "a read of a field private to the core",
            "fn t(s: *const z_loaned_session_t) -> *mut u8 {\n    unsafe { (*s)._cnt }\n}\n",
            "a field private to a core type",
        ),
        refused(
            "a private helper of the interface",
            "use crate::ext_interface::holds;\n",
            "`private` to the core",
        ),
        refused(
            "the interface whole",
            "use crate::ext_interface::*;\n",
            "the interface module whole",
        ),
        (
            "the core names a door",
            "",
            vec![("session.rs", Some(session_names_a_door))],
            doors(),
            true,
            "names the extension door `e2e_sender`",
        ),
        (
            "the interface names a door in a comment",
            "",
            vec![("ext_interface.rs", Some(interface_names_a_door))],
            doors(),
            true,
            "names the extension door `e2e`",
        ),
        (
            "a door's own module names another door",
            "",
            vec![(
                "e2e_sender/part.rs",
                Some("use crate::e2e::thing;\n".to_string()),
            )],
            doors(),
            false,
            "",
        ),
        (
            "a door's own module is held to the doors' rules",
            "",
            vec![(
                "e2e_sender/part.rs",
                Some("use crate::session::session_handle;\n".to_string()),
            )],
            doors(),
            true,
            "e2e_sender/part.rs:1 names `crate::session::session_handle`",
        ),
        (
            "a door's tests name the core's own",
            "#[cfg(test)]\nmod tests {\n    use crate::session::session_handle;\n}\n",
            vec![],
            doors(),
            false,
            "",
        ),
        (
            "a door's test module in a file of its own names the core's own",
            "#[cfg(all(test, unix))]\n#[path = \"e2e_sender/part.rs\"]\nmod part;\n",
            vec![(
                "e2e_sender/part.rs",
                Some("use crate::session::session_handle;\n".to_string()),
            )],
            doors(),
            false,
            "",
        ),
        (
            "the core's tests name a door",
            "",
            vec![("session.rs", Some(session_tests_name_a_door))],
            doors(),
            false,
            "",
        ),
        (
            "a listed door with no file",
            "",
            vec![],
            vec!["e2e", "e2e_sender", "instance_key"],
            true,
            "EXTENSION_DOORS names `instance_key`",
        ),
        (
            "no interface",
            "",
            vec![("ext_interface.rs", None)],
            doors(),
            true,
            "has no `ext_interface.rs`",
        ),
        refused(
            "a loan of no size kept in a field",
            "struct Kept {\n    publisher: z_loaned_publisher_t,\n}\n",
            "declares of no size",
        ),
        refused(
            "a loan of no size read into a local",
            concat!(
                "unsafe fn v(p: *const z_loaned_publisher_t) {\n",
                "    let _kept: z_loaned_publisher_t = core::ptr::read(p);\n}\n",
            ),
            "declares of no size",
        ),
        refused(
            "the size of a loan of no size",
            "fn w() -> usize {\n    core::mem::size_of::<z_loaned_publisher_t>()\n}\n",
            "declares of no size",
        ),
        (
            "a loan of no size pointed at, referred to and cast to",
            concat!(
                "fn x(p: *const z_loaned_publisher_t, q: &z_loaned_publisher_t) ",
                "-> *mut z_loaned_publisher_t {\n",
                "    p.cast::<z_loaned_publisher_t>().cast_mut()\n}\n",
            ),
            vec![],
            doors(),
            false,
            "",
        ),
        (
            "a loan the view sizes as the core's, kept in a field",
            "struct Held {\n    session: z_loaned_session_t,\n}\n",
            vec![],
            doors(),
            false,
            "",
        ),
    ]
}

/// (name, core files, doors, substring the refusal carries): nothing to read is refused.
type ZeroExtRow = (
    &'static str,
    Vec<(&'static str, Option<&'static str>)>,
    Vec<&'static str>,
    &'static str,
);

fn zero_extension_rows() -> Vec<ZeroExtRow> {
    vec![
        (
            "no crate root",
            vec![("lib.rs", None)],
            EXT_DOORS.to_vec(),
            "no crate root",
        ),
        (
            "no door file",
            vec![],
            vec!["absent"],
            "no extension door file",
        ),
        (
            "no crate root of the doors' library",
            vec![("../../wz-capi-pico-ext/src/lib.rs", None)],
            EXT_DOORS.to_vec(),
            "no crate root of the doors' library",
        ),
    ]
}

/// (name, view, substring the refusal carries): without the view, refused.
const VIEW_ROWS: [(&str, Option<&str>, &str); 2] = [
    ("no view of the core", None, "no view of the core"),
    (
        "a view with no type of no size",
        Some("pub mod abi {}\n"),
        "no type of no size",
    ),
];

/// The library's dependencies, not the tests'.
fn pico_dependencies() -> BTreeSet<String> {
    let meta = serde_json::json!({
        "packages": [{
            "name": PICO,
            "id": PICO,
            "manifest_path": "/fixture/wz-capi-pico/Cargo.toml",
            "dependencies": [
                dep("wz-capi-port", None, None),
                dep("wz-session-core", None, Some("cfg(unix)")),
                dep("wz-test-support", Some("dev"), None),
            ],
        }],
        "workspace_members": [PICO],
    });
    let corpus = Corpus::in_memory(Vec::<(String, String)>::new());
    pico_crate(&meta, &fixture_tree(&corpus))
        .map(|(_, deps)| deps)
        .unwrap_or_default()
}

/// The rows of rules 4 to 8, run: how many did not hold.
fn extension_selftest(report: &mut Report) -> usize {
    let mut bad = 0;
    for (name, door, core, doors, should_fail, needle) in extension_rows() {
        let core: Vec<(&str, Option<&str>)> =
            core.iter().map(|(n, t)| (*n, t.as_deref())).collect();
        let corpus = extension_fixture(door, &core, Some(EXT_VIEW));
        let findings = match grade_fixture(&corpus, &doors) {
            Ok((findings, _)) => findings,
            Err(e) => vec![format!("cannot grade: {e}")],
        };
        let ok = row_held(&findings, should_fail, needle);
        row_line(
            report,
            ok,
            name,
            if findings.is_empty() {
                "accepted"
            } else {
                "refused"
            },
        );
        if !ok {
            bad += 1;
            for f in &findings {
                report.err(format!("      {f}"));
            }
        }
    }
    for (name, core, doors, needle) in zero_extension_rows() {
        let corpus = extension_fixture("", &core, Some(EXT_VIEW));
        let ok = matches!(grade_fixture(&corpus, &doors), Err(e) if e.contains(needle));
        row_line(report, ok, name, "refused");
        if !ok {
            bad += 1;
        }
    }
    for (name, view, needle) in VIEW_ROWS {
        let corpus = extension_fixture("", &[], view);
        let ok = matches!(grade_fixture(&corpus, &EXT_DOORS), Err(e) if e.contains(needle));
        row_line(report, ok, name, "refused");
        if !ok {
            bad += 1;
        }
    }
    let deps = pico_dependencies();
    let ok = deps == BTreeSet::from(["wz_capi_port".to_string(), "wz_session_core".to_string()]);
    report.out(format!(
        "  selftest {} the library's dependencies, not the tests'",
        if ok { "ok  " } else { "BAD " }
    ));
    if !ok {
        bad += 1;
        report.err(format!(
            "      read {}",
            crate::text::py_str_list(&deps.iter().collect::<Vec<_>>())
        ));
    }
    bad
}

fn selftest() -> Report {
    let mut report = Report::default();
    let mut bad = graph_rows(&mut report);
    let stray: Vec<&str> = IN_CORE
        .iter()
        .copied()
        .filter(|s| SERVER_STEM.match_(s).is_none())
        .collect();
    if stray.is_empty() {
        report.out("  selftest ok   IN_CORE names only server-layer stems");
    } else {
        report.err(format!(
            "  selftest BAD  IN_CORE names non-server stems: {}",
            crate::text::py_str_list(&stray)
        ));
        bad += 1;
    }
    bad += extension_selftest(&mut report);
    if bad > 0 {
        report.code = 1;
        report.err(format!("  layer-direction selftest FAIL: {bad} row(s)"));
        return report;
    }
    report.out("  layer-direction selftest: every row held");
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "layer_direction_gate");
    }

    #[test]
    fn layer_direction_gate_graph_and_source_rows_hold() {
        let mut report = Report::default();
        assert_eq!(graph_rows(&mut report), 0, "{}", report.stderr);
        assert_eq!(report.stdout.lines().count(), 36 + 4);
    }

    #[test]
    fn layer_direction_gate_extension_rows_hold() {
        let mut report = Report::default();
        assert_eq!(extension_selftest(&mut report), 0, "{}", report.stderr);
        assert_eq!(report.stdout.lines().count(), 56 + 3 + 2 + 1);
    }

    #[test]
    fn layer_direction_gate_selftest_passes_and_says_so() {
        let report = selftest();
        assert_eq!(report.code, 0, "{}", report.stderr);
        assert!(report
            .stdout
            .ends_with("  layer-direction selftest: every row held\n"));
        assert!(report.stdout.contains("  selftest ok   agrees: accepted\n"));
    }

    #[test]
    fn layer_direction_gate_names_the_line_of_an_upper_path() {
        let fixture = Fixture {
            core_line: "use wz_storage::Volume;\n",
            ..Fixture::default()
        };
        let (corpus, meta) = fixture.build();
        let (findings, census) =
            grade(&meta, &["storage_manager"], &fixture_tree(&corpus)).unwrap();
        assert_eq!(
            findings,
            [concat!(
                "wz-session-core/src/lib",
                ".rs:2 names an upper crate's path: use wz_storage::Volume;"
            )]
        );
        assert_eq!(
            census,
            "1 server module(s) still in wz-session-core of 1 listed; 0 of 5 upper crate(s) \
             built; 3 platform crate(s) read; 4 core Rust file(s) read; 1 manifest(s) read"
        );
    }

    #[test]
    fn layer_direction_gate_refuses_a_tree_with_no_manifest() {
        let fixture = Fixture {
            manifests: Vec::new(),
            ..Fixture::default()
        };
        let (corpus, meta) = fixture.build();
        assert_eq!(
            grade(&meta, &["storage_manager"], &fixture_tree(&corpus)).unwrap_err(),
            "/fixture-root: no manifest"
        );
    }

    #[test]
    fn layer_direction_gate_refuses_a_core_with_no_source() {
        let (_, meta) = Fixture::default().build();
        let corpus = Corpus::in_memory(Vec::<(String, String)>::new());
        assert_eq!(
            grade(&meta, &[], &fixture_tree(&corpus)).unwrap_err(),
            "/fixture-root/wz-session-core/src: no source directory"
        );
    }

    #[test]
    fn layer_direction_gate_reads_a_use_tree_into_leaves() {
        let leaves = use_leaves("crate::a::{b, c::d as e, f::*, self}");
        let shown: Vec<(String, Option<String>)> = leaves
            .into_iter()
            .map(|(segs, alias)| (segs.join("::"), alias))
            .collect();
        assert_eq!(
            shown,
            [
                ("crate::a::b".to_string(), Some("b".to_string())),
                ("crate::a::c::d".to_string(), Some("e".to_string())),
                ("crate::a::f".to_string(), None),
                ("crate::a::self".to_string(), Some("self".to_string())),
            ]
        );
    }

    #[test]
    fn layer_direction_gate_reads_a_structs_fields_and_their_visibility() {
        let text = "pub struct S<T: B<u8>> {\n    #[x]\n    pub a: Vec<(u8, u16)>,\n    \
                    pub(crate) b: fn(u8) -> u8,\n    c: u8,\n}\n";
        assert_eq!(
            struct_fields(text, "S").unwrap(),
            [
                ("a".to_string(), true),
                ("b".to_string(), false),
                ("c".to_string(), false)
            ]
        );
        assert!(struct_fields(text, "T").is_none());
    }

    #[test]
    fn layer_direction_gate_refuses_a_bad_mode_by_name() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let report = GATE.main(&cx, &["--list".to_string()]);
        assert_eq!(report.code, 2);
        assert_eq!(
            report.stderr,
            "usage: wz-verify layer_direction_gate --check | --selftest (a mode is required; there is \
             no default)\n"
        );
        assert_eq!(GATE.main(&cx, &[]).code, 2);
    }
}
