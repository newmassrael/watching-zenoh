// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `deterministic-test-layer`: a unit test module reaches no wall clock, no host socket, no
//! thread of its own, no host randomness and no process; a module that must is a row of the
//! system layer's table, with its reason.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! deterministic_test_layer_gate`. It is the port of the script of the same name, whose output it
//! gave byte for byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! A unit test module reaches no wall clock, no host socket, no thread of its own, no host
//! randomness, no process and no state the tests of its process share; a module that must is a row
//! of the system layer's table, with its reason (`docs/deterministic-tests.md`, sections 4 and 5). The population is every test file of a
//! crate with a tracked manifest under `crates/`, read with comments and literal bodies blanked and
//! placed in the cargo target it is compiled into. A reach from a module not in the table, and a
//! row for a module that reaches nothing or is gone, are findings.
//!
//! A crate's `tests/system/` is the system layer by its place
//! (`docs/design/system-test-place.md`): a module there may reach the host, and has no row. What it
//! may do there is `host_test_rule_gate`'s. A module outside it that takes a file of it by a
//! `#[path]` reaches what the file reaches, and is refused as any other.
//!
//! A product file of a covered crate holds test modules of its own: each outermost
//! inline module that a `cfg` naming `test` (and not as `not(test)`) compiles only into a test
//! build is a module of the population. Its text is the module with the attributes on it, its path
//! the file's followed by the inline modules that hold it and its own name
//! (`crates/wz-session-core/src/held_tick.rs::tests`); an inline module inside it is part of its
//! text. It has no place, so it reaches what its text names: what it takes from its file's product
//! items is not read, as a product item never is. A scoped thread is a thread of the test's own,
//! so the thread source names `thread::scope` too, and so does a runtime that runs a test on
//! workers or a blocking pool. A cfg's literal is blanked, so `flavor = "multi_thread"` alone is
//! not read; the `worker_threads` beside it, or the builder's `new_multi_thread`, is.
//!
//! The clock of the async runtime is the host's while it runs and no wall clock while it is paused,
//! so a module that names it reaches the clock by its tests: `tokio::time` in a test that does not
//! say it pauses it, or in a function of the module such a test calls. A function whose tests are all
//! paused reads none. A pause says nothing of the threads: a paused clock goes on while a thread of the
//! product's own is still at work, which this gate does not see.
//!
//! A module under `#[cfg(any(miri, clippy))]` is no module of the population: no test binary holds
//! it, and the interpreter that runs it (Miri) orders its threads by a seed and keeps a clock of
//! its own, so what it finds it finds in every run. Clippy compiles it, so it stays well formed.
//!
//! # Differences from the script
//!
//! 1. The population is the corpus's: the tracked files and the untracked ones git does not
//!    ignore. The script lists `git ls-files -- crates`, tracked files alone, so an untracked
//!    test module that is not ignored is read here and not there.
//! 2. Comments and literal bodies are blanked by the language's lexer (`wz_corpus::strip`), not
//!    by `rust_comments.py`; the cases where the two differ are listed in `wz-corpus`.
//! 3. A file that is not UTF-8 is read with its invalid bytes replaced, where the script stops
//!    with a traceback; a corpus that cannot be read ends with
//!    `deterministic-test-layer: FAIL -- <error>` and exit 1.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::LazyLock;

use wz_corpus::argparse::{Arg, Cli, Group};
use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus, Literals};

use crate::gate::{prog, Context, Gate, Origin, Reads, Report};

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

/// The system layer's table, relative to the root.
pub const TABLE: &str = "docs/deterministic-tests/system-layer.tsv";

/// The ratchet of the lines of the lib test modules that read the wall clock or sleep, relative
/// to the root (`docs/deterministic-tests/counting-tests.md`, section 5): a row per module with
/// any, holding their count, which a module that moves to the world or the harness lowers.
pub const CLOCK_TABLE: &str = "docs/deterministic-tests/wall-clock-lines.tsv";

const CLOCK_HEADER: [&str; 2] = ["path", "lines"];

/// The modules of the tests' harness: the simulated world. They have no row. The host's guard, the
/// one place a test whose subject is the host reads the wall clock or sleeps, is a crate's product
/// (`crates/wz-host-test-support/src/stall.rs`), so no test module is it.
const HARNESS: [&str; 1] = ["crates/wz-capi-coop/src/tests/sim.rs"];

/// The crates whose test modules are the interoperation suites: the census gives their modules
/// kind `system` and every other crate's kind `pending`.
const SYSTEM_CRATES: [&str; 2] = [
    "crates/wz-integration-tests",
    "crates/wz-host-interop-tests",
];
const CENSUS_REASON: &str = "census 2026-12-10: reached before the gate read it";

/// Where a crate keeps its tests of the host, below its directory
/// (`docs/design/system-test-place.md`): a module there is of the system layer by its path.
const PLACE: &str = "tests/system/";

const HEADER: [&str; 4] = ["path", "kind", "sources", "reason"];
const KINDS: [&str; 2] = ["pending", "system"];

/// What a unit test module may not reach, by source, in the order of the script's table; each
/// needle is read in text with comments and literal bodies blanked.
const SOURCES: &[(&str, &[&str])] = &[
    (
        "clock",
        &[
            r"\bInstant::now\b",
            r"\bSystemTime\b",
            r"\bthread::sleep\b",
            r"\bPosixClock\b",
            // The guard of the host's tests waits on the wall clock for the module that takes it.
            r"\bwz_host_test_support::stall\b",
        ],
    ),
    (
        "socket",
        &[
            // Each type of the host's is read after the variants that bear its name go
            // ([`SOCKET_VARIANT`]).
            r"\bUdpSocket\b",
            r"\bTcpListener\b",
            r"\bTcpStream\b",
            r"\bPosixLinks\b",
            r"\bhost_links\b",
            r"\bPosixTcpDial\b",
            r"\bRouter::start",
            r"\bUnixStream\b",
            r"\bUnixListener\b",
            r"\bUnixDatagram\b",
            r"\bsocket2::",
            // The shared test support's port pickers and binders: each binds a host socket to
            // find or hold a port, and a port it hands back is free only until another process
            // takes it.
            r"\bfree_port\b",
            r"\brefusing_port\b",
            r"\bbind_unautoselected\b",
        ],
    ),
    (
        "thread",
        &[
            r"\bthread::spawn\b",
            r"\bthread::Builder\b",
            r"\bthread::scope\b",
            r"\bspawn_blocking\b",
            r"\bnew_multi_thread\b",
            r"\bworker_threads\b",
        ],
    ),
    (
        "random",
        &[
            r"\bPosixEntropy\b",
            r"\brand::",
            r"\bOsRng\b",
            r"\bgetrandom\b",
        ],
    ),
    ("process", &[r"\bCommand::new\b"]),
    // State every test of one process shares: libtest runs a binary's tests on threads of that
    // process, so a write here is read by whichever test the schedule puts after it.
    (
        "global",
        &[
            r"\benv::set_var\b",
            r"\benv::remove_var\b",
            r"\bset_current_dir\b",
            // An item's keyword, not a lifetime: `&'static mut T` is a reference to a value of
            // the test's own (a block it leaked), which no other test reaches.
            r"(?<!')\bstatic mut\b",
        ],
    ),
];

/// Each source's needles: the text a match must hold (the pattern without its `\b`s and the
/// lookbehind that opens it), which is searched for first, and the pattern.
static NEEDLES: LazyLock<Vec<Vec<(String, Re)>>> = LazyLock::new(|| {
    SOURCES
        .iter()
        .map(|(_, patterns)| {
            patterns
                .iter()
                .map(|p| {
                    let literal = p.replace(r"\b", "").replace("(?<!')", "");
                    (literal, Re::new(p, pyre::NONE))
                })
                .collect()
        })
        .collect()
});

/// An enum's variant that bears the name of one of the host's socket types (`Framing::TcpStream`):
/// a path through a type ends in it, where a module's path, which begins in lower case, ends in
/// the host's type (`net::TcpStream`). A path that goes on past the name (`Net::UdpSocket::bind`)
/// is the type's.
static SOCKET_VARIANT: LazyLock<Re> = LazyLock::new(|| {
    re(
        r"\b[A-Z][A-Za-z0-9_]*::(?:Udp|Tcp|Unix)(?:Socket|Listener|Stream|Datagram)\b(?!::)",
        pyre::NONE,
    )
});

/// What joins a product file's path to the inline modules that hold an inline test module.
const INLINE_SEP: &str = "::";

const IDENT: &str = "[A-Za-z_][A-Za-z0-9_]*";

fn re(pattern: &str, flags: pyre::Flags) -> Re {
    Re::new(&pattern.replace("{IDENT}", IDENT), flags)
}

/// A top-level item of a file: rustfmt puts each at the first column.
static ITEM_HEAD: LazyLock<Re> = LazyLock::new(|| {
    re(
        r"^(?:pub(?:\([^)]*\))?\s+)?(?:(?:async|unsafe|const|extern)\s+)*(?:fn|type|const|static|struct|enum|union|trait)\s+({IDENT})",
        pyre::M,
    )
});
static IMPL_HEAD: LazyLock<Re> = LazyLock::new(|| re(r"^(?:unsafe\s+)?impl\b", pyre::M));
static INLINE_MOD: LazyLock<Re> = LazyLock::new(|| re(r"\bmod\s+({IDENT})\s*\{", pyre::NONE));
/// A `mod name;` declaration, on a line of its own after any attribute on it.
static MOD_DECL: LazyLock<Re> = LazyLock::new(|| {
    re(
        r"^[ \t]*(?:#\[[^\]\n]*\][ \t]*)*(?:pub(?:\([^)]*\))?[ \t]+)?mod[ \t]+({IDENT})[ \t]*;",
        pyre::M,
    )
});
static MOD_DECL_HINT: LazyLock<Re> = LazyLock::new(|| re(r"\bmod\s+{IDENT}\s*;", pyre::NONE));
static PATH_ATTR: LazyLock<Re> =
    LazyLock::new(|| re(r#"#\[\s*path\s*=\s*"([^"\\]*)"\s*\]"#, pyre::NONE));
static CFG_ATTR: LazyLock<Re> = LazyLock::new(|| re(r"#\[\s*cfg\s*\(([^\]]*)\)\s*\]", pyre::NONE));
/// The `cfg` of a module the interpreter alone runs, as rustfmt writes it.
static INTERPRETED: LazyLock<Re> =
    LazyLock::new(|| re(r"#\[cfg\(any\(miri, clippy\)\)\]", pyre::NONE));
static NOT_TEST: LazyLock<Re> = LazyLock::new(|| re(r"\bnot\s*\(\s*test\s*\)", pyre::NONE));
static TEST_WORD: LazyLock<Re> = LazyLock::new(|| re(r"\btest\b", pyre::NONE));
/// A visibility that ends where an item's keyword starts.
static VIS_TAIL: LazyLock<Re> = LazyLock::new(|| re(r"pub(?:\([^)]*\))?\s+$", pyre::NONE));
static PACKAGE: LazyLock<Re> = LazyLock::new(|| re(r"^\s*\[package\]\s*$", pyre::M));
/// A target root cargo finds by itself, as a path below its crate's directory.
static TARGET_ROOT: LazyLock<Re> = LazyLock::new(|| {
    re(
        r"^(?:src/(?:lib|main)\.rs|(?:src/bin|tests|benches|examples)/(?:[^/]+\.rs|[^/]+/main\.rs))$",
        pyre::NONE,
    )
});
const TARGET_TABLES: [&str; 5] = ["[lib]", "[[bin]]", "[[test]]", "[[bench]]", "[[example]]"];
static TARGET_PATH: LazyLock<Re> = LazyLock::new(|| re(r#"path\s*=\s*"([^"]*)""#, pyre::NONE));
static USE_DECL: LazyLock<Re> = LazyLock::new(|| re(r"\buse\s+([^;]*);", pyre::NONE));
static PATH_EXPR: LazyLock<Re> = LazyLock::new(|| {
    re(
        r"(?<![A-Za-z0-9_:])((?:super|crate|self)(?:::{IDENT})+)",
        pyre::NONE,
    )
});
static IMPL_PREFIX: LazyLock<Re> = LazyLock::new(|| re(r"^(?:unsafe\s+)?impl\s*", pyre::NONE));
static WHERE: LazyLock<Re> = LazyLock::new(|| re(r"\bwhere\b", pyre::NONE));
static FOR: LazyLock<Re> = LazyLock::new(|| re(r"\bfor\b", pyre::NONE));
static SELF_PREFIX: LazyLock<Re> =
    LazyLock::new(|| re(r"^[\s&]*(?:'{IDENT}\s+)?(?:mut\s+|dyn\s+)?", pyre::NONE));
static TYPE_PATH: LazyLock<Re> = LazyLock::new(|| re(r"{IDENT}(?:::{IDENT})*", pyre::NONE));
static RENAME: LazyLock<Re> = LazyLock::new(|| re(r"\s+as\s+{IDENT}$", pyre::NONE));
static SPACES: LazyLock<Re> = LazyLock::new(|| re(r"\s+", pyre::NONE));
/// A line that reads the wall clock or sleeps, read with comments and literal bodies blanked.
static CLOCK_LINE: LazyLock<Re> =
    LazyLock::new(|| re(r"\bthread::sleep\b|\bInstant::now\b", pyre::NONE));

/// A population of no module or a table of no row: the gate has nothing to judge, which is
/// never a pass.
#[derive(Debug, PartialEq, Eq)]
pub struct LostSubject(String);

/// A set of sources, one bit each in the order of [`SOURCES`].
type Sources = u8;

/// The bit of the source `clock`, the first of [`SOURCES`].
const CLOCK: Sources = 1;

fn source_names(set: Sources) -> Vec<&'static str> {
    SOURCES
        .iter()
        .enumerate()
        .filter(|(i, _)| set & (1 << i) != 0)
        .map(|(_, (name, _))| *name)
        .collect()
}

/// The sources whose needles the text names.
fn direct(text: &str) -> Sources {
    let plain = SOCKET_VARIANT.sub_str(text, "");
    let text = plain.as_str();
    let mut set = 0;
    for (i, needles) in NEEDLES.iter().enumerate() {
        if needles
            .iter()
            .any(|(literal, needle)| text.contains(literal.as_str()) && needle.is_match(text))
        {
            set |= 1 << i;
        }
    }
    set
}

/// A function's head, from its visibility.
static FN_HEAD: LazyLock<Re> = LazyLock::new(|| {
    re(
        r"(?:\bpub(?:\([^)]*\))?\s+)?(?:\b(?:async|unsafe|const)\s+)*\bfn\s+({IDENT})[^{;]*\{",
        pyre::NONE,
    )
});
static TEST_ATTR: LazyLock<Re> = LazyLock::new(|| re(r"#\[\s*(?:{IDENT}::)*test\b", pyre::NONE));
/// What pauses the clock of the runtime a test runs on, in its attribute or its body, and what
/// lets it go again.
static PAUSED: LazyLock<Re> = LazyLock::new(|| {
    re(
        r"\bstart_paused\s*(?:=|\()\s*true\b|\btime::pause\s*\(",
        pyre::NONE,
    )
});
static RESUMED: LazyLock<Re> = LazyLock::new(|| re(r"\btime::resume\s*\(", pyre::NONE));
/// The functions of the runtime's clock, by their names in `tokio::time`.
const RUNTIME_WAITS: &str = "sleep|sleep_until|timeout|timeout_at|interval|interval_at";

/// How a text names the clock of the async runtime: its reads of now, and all its calls.
struct RuntimeClock {
    now: Re,
    any: Re,
}

impl RuntimeClock {
    /// By the paths the text writes whole and the names its `use`s bind.
    fn of(text: &str) -> Self {
        let mut roots = vec![r"\btokio::time::".to_string()];
        let mut nows = Vec::new();
        let mut waits = Vec::new();
        for tree in USE_DECL.findall(text) {
            for path in expand_use(&tree) {
                let path: Vec<&str> = path.iter().map(String::as_str).collect();
                match path[..] {
                    ["tokio", "time"] => roots.push(r"(?<!:)\btime::".to_string()),
                    ["tokio", "time", "Instant"] => {
                        nows.push(r"(?<!:)\bInstant::now\b".to_string())
                    }
                    ["tokio", "time", wait] if RUNTIME_WAITS.split('|').any(|w| w == wait) => {
                        waits.push(format!(r"(?<![:.])\b{wait}\s*\("));
                    }
                    _ => {}
                }
            }
        }
        for root in &roots {
            nows.push(format!(r"{root}Instant::now\b"));
            waits.push(format!(r"{root}(?:{RUNTIME_WAITS})\b"));
        }
        let now = nows.join("|");
        RuntimeClock {
            any: Re::new(&format!("{now}|{}", waits.join("|")), pyre::NONE),
            now: Re::new(&now, pyre::NONE),
        }
    }
}

/// The sources a module's own text reaches: its needles', with the async runtime's clock read by
/// whether each test pauses it. Paused, it moves by what the test's tasks wait for and is no wall
/// clock; running, it is the host's, in a test that calls it itself or through a function of the
/// module. The pause has to stand in the test: a clock paused elsewhere is read as the host's.
fn of_module(text: &str) -> Sources {
    if !text.contains("tokio") {
        return direct(text);
    }
    let clock = RuntimeClock::of(text);
    if !clock.any.is_match(text) {
        return direct(text);
    }
    // Each function by its name, its text with the attributes on it, and where that stands.
    let functions: Vec<(&str, usize, usize)> = FN_HEAD
        .finditer(text)
        .iter()
        .map(|m| {
            (
                m.g(1),
                attrs_before(text, m.start()),
                span_end(text, m.end() - 1),
            )
        })
        .collect();
    let mut plain = String::with_capacity(text.len());
    let mut at = 0;
    let mut timed: HashSet<&str> = HashSet::new();
    let mut running: Vec<(&str, HashSet<&str>)> = Vec::new();
    let mut helpers: Vec<(&str, HashSet<&str>)> = Vec::new();
    for &(name, start, end) in &functions {
        let body = &text[start..end];
        let paused = PAUSED.is_match(body) && !RESUMED.is_match(body);
        if paused && start >= at {
            plain.push_str(&text[at..start]);
            plain.push_str(&clock.now.sub_str(body, ""));
            at = end;
        }
        if paused {
            continue;
        }
        if clock.any.is_match(body) {
            timed.insert(name);
        }
        if TEST_ATTR.is_match(body) {
            running.push((name, referred(body)));
        } else {
            helpers.push((name, referred(body)));
        }
    }
    plain.push_str(&text[at..]);
    // A helper of a helper that waits, waits.
    while let Some(more) = helpers
        .iter()
        .find(|(name, names)| !timed.contains(name) && !names.is_disjoint(&timed))
    {
        timed.insert(more.0);
    }
    let waits = running
        .iter()
        .any(|(name, names)| timed.contains(name) || !names.is_disjoint(&timed));
    let set = direct(&plain);
    if waits {
        set | CLOCK
    } else {
        set
    }
}

/// Whether a path below a crate's directory is a test module's.
pub fn is_test_path(rel: &str) -> bool {
    let parts: Vec<&str> = rel.split('/').collect();
    let (leaf, dirs) = parts.split_last().expect("split gives one part at least");
    leaf.ends_with(".rs")
        && (dirs.contains(&"tests")
            || dirs.contains(&"benches")
            || *leaf == "tests.rs"
            || leaf.ends_with("_tests.rs"))
}

/// The deepest covered crate whose directory holds a path; the first directory below
/// `crates/` for a path no covered crate holds.
pub fn owner(path: &str, crates: &[String]) -> String {
    let mut best = "";
    for krate in crates {
        if path.starts_with(&format!("{krate}/")) && krate.len() > best.len() {
            best = krate;
        }
    }
    if best.is_empty() {
        path.split('/').take(2).collect::<Vec<_>>().join("/")
    } else {
        best.to_string()
    }
}

/// The part of `path` after its crate's directory and the slash.
fn below<'p>(path: &'p str, krate: &str) -> &'p str {
    path.get(krate.len() + 1..).unwrap_or("")
}

/// Whether a module is of the system layer by where its file is.
pub fn in_place(path: &str, crates: &[String]) -> bool {
    below(path, &owner(path, crates)).starts_with(PLACE)
}

/// The directory of each manifest below `crates/` that declares a package.
pub fn covered_crates<'a>(manifests: impl IntoIterator<Item = (&'a str, &'a str)>) -> Vec<String> {
    let mut out: Vec<String> = manifests
        .into_iter()
        .filter(|(path, text)| {
            path.starts_with("crates/") && path.matches('/').count() >= 2 && PACKAGE.is_match(text)
        })
        .map(|(path, _)| py::dirname(path))
        .collect();
    out.sort();
    out
}

/// The `path` of each target table of a manifest, relative to its crate's directory.
pub fn target_paths(manifest: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_target = false;
    for line in py::splitlines(manifest) {
        let cell = py::strip(line);
        if cell.starts_with('[') {
            in_target = TARGET_TABLES.contains(&cell);
            continue;
        }
        if in_target {
            if let Some(m) = TARGET_PATH.match_(cell) {
                out.push(m.g(1).to_string());
            }
        }
    }
    out
}

/// A module's path from its target's root: `("crate", ..)`.
type ModPath = Vec<String>;

/// The target root and the module a file is by its path alone, where the compiler would look
/// for its declaration; None outside the directories of a crate's targets.
pub fn derived_place(path: &str, krate: &str, tree: &Tree) -> Option<(String, ModPath)> {
    let rel = below(path, krate);
    let stem = rel.strip_suffix(".rs")?;
    let parts: Vec<&str> = stem.split('/').collect();
    let mut segs: Vec<&str>;
    let root: String;
    if ["tests", "benches", "examples"].contains(&parts[0]) || parts.starts_with(&["src", "bin"]) {
        let k = if parts[0] == "src" { 3 } else { 2 };
        if parts.len() <= k {
            root = rel.to_string();
            segs = Vec::new();
        } else {
            root = format!("{}/main.rs", parts[..k].join("/"));
            segs = parts[k..].to_vec();
        }
        if segs == ["main"] {
            segs.clear();
        }
    } else if parts[0] == "src" {
        let lone_main =
            !tree.has(&format!("{krate}/src/lib.rs")) && tree.has(&format!("{krate}/src/main.rs"));
        root = if lone_main {
            "src/main.rs"
        } else {
            "src/lib.rs"
        }
        .to_string();
        segs = parts[1..].to_vec();
        if segs == ["lib"] || segs == ["main"] {
            segs.clear();
        }
    } else {
        return None;
    }
    if segs.last() == Some(&"mod") {
        segs.pop();
    }
    let mut module = vec!["crate".to_string()];
    module.extend(segs.iter().map(|s| s.to_string()));
    Some((format!("{krate}/{root}"), module))
}

/// Where the item starting at a position ends: after the brace that closes its body, or after
/// a semicolon outside every bracket, whichever comes first.
fn span_end(text: &str, start: usize) -> usize {
    let bytes = text.as_bytes();
    let mut depth: i64 = 0;
    for (i, &ch) in bytes.iter().enumerate().skip(start) {
        match ch {
            b'{' | b'[' | b'(' => depth += 1,
            b'}' | b']' | b')' => {
                depth -= 1;
                if depth == 0 && ch == b'}' {
                    return i + 1;
                }
            }
            b';' if depth == 0 => return i + 1,
            _ => {}
        }
    }
    text.len()
}

/// The last segment of the type an impl block's head (up to its body) is for.
pub fn impl_self(head: &str) -> Option<String> {
    let mut rest = IMPL_PREFIX.sub_str(head, "");
    if rest.starts_with('<') {
        let bytes = rest.as_bytes();
        let (mut depth, mut end) = (0i64, rest.len());
        for (j, &ch) in bytes.iter().enumerate() {
            if ch == b'<' {
                depth += 1;
            } else if ch == b'>' && (j == 0 || bytes[j - 1] != b'-') {
                depth -= 1;
                if depth == 0 {
                    end = j + 1;
                    break;
                }
            }
        }
        rest = rest[end..].to_string();
    }
    if let Some(m) = WHERE.search(&rest) {
        rest = rest[..m.start()].to_string();
    }
    if let Some(last) = FOR.finditer(&rest).last() {
        rest = rest[last.end()..].to_string();
    }
    let rest = SELF_PREFIX.sub_str(&rest, "");
    let m = TYPE_PATH.match_(&rest)?;
    Some(m.whole().rsplit("::").next().unwrap_or("").to_string())
}

/// Each top-level item of a file by name: the span of its definition and, for a type, of each
/// impl block for it.
fn items_of(text: &str) -> BTreeMap<String, Vec<(usize, usize)>> {
    let mut items: BTreeMap<String, Vec<(usize, usize)>> = BTreeMap::new();
    for m in ITEM_HEAD.finditer(text) {
        items
            .entry(m.g(1).to_string())
            .or_default()
            .push((m.start(), span_end(text, m.start())));
    }
    for m in IMPL_HEAD.finditer(text) {
        let end = span_end(text, m.start());
        let head_end = match text[m.start()..].find('{') {
            Some(at) => m.start() + at,
            None => end,
        };
        let head = text.get(m.start()..head_end).unwrap_or("");
        if let Some(name) = impl_self(head) {
            if !name.is_empty() {
                items.entry(name).or_default().push((m.start(), end));
            }
        }
    }
    items
}

fn inline_mods(text: &str) -> Vec<(usize, usize)> {
    INLINE_MOD
        .finditer(text)
        .iter()
        .map(|m| (m.start(), span_end(text, m.end() - 1)))
        .collect()
}

/// Where the outer attributes that end at a position start: the position itself when none
/// does.
fn attrs_before(text: &str, pos: usize) -> usize {
    let bytes = text.as_bytes();
    let mut start = pos;
    loop {
        let mut j = start;
        while let Some(c) = text[..j].chars().next_back() {
            if !py::is_space(c) {
                break;
            }
            j -= c.len_utf8();
        }
        if j == 0 || bytes[j - 1] != b']' {
            return start;
        }
        let mut depth = 0i64;
        let mut k = j as i64 - 1;
        while k >= 0 {
            match bytes[k as usize] {
                b']' => depth += 1,
                b'[' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
            k -= 1;
        }
        if k <= 0 || bytes[k as usize - 1] != b'#' {
            return start;
        }
        start = k as usize - 1;
    }
}

/// How many inline modules of its file hold a position.
fn depth_at(mods: &[(usize, usize)], pos: usize) -> usize {
    mods.iter().filter(|(a, b)| *a <= pos && pos < *b).count()
}

/// A `mod name;` a file declares: its name, the inline modules that hold it, outermost first,
/// and the value of its `#[path]`.
type Decl = (String, Vec<String>, Option<String>);

/// Each `mod name;` a file declares, found in its text with comments and literal bodies
/// blanked; a `#[path]` is read at the same place in the text with only the comments taken
/// out, which has the same length.
fn declared<'a>(
    source: &str,
    text: &str,
    kept: impl FnOnce() -> Result<&'a str, String>,
) -> Result<Vec<Decl>, String> {
    if !MOD_DECL_HINT.is_match(source) {
        return Ok(Vec::new());
    }
    let inline: Vec<(usize, usize, String)> = INLINE_MOD
        .finditer(text)
        .iter()
        .map(|m| (m.start(), span_end(text, m.end() - 1), m.g(1).to_string()))
        .collect();
    let mut kept = Some(kept);
    let mut kept_text: &str = "";
    let mut out = Vec::new();
    for m in MOD_DECL.finditer(text) {
        let names: Vec<String> = inline
            .iter()
            .filter(|(a, b, _)| *a < m.start() && m.start() < *b)
            .map(|(_, _, name)| name.clone())
            .collect();
        let head = attrs_before(text, m.start());
        let name_at = offset(text, m.g(1));
        let mut attr = None;
        if text[head..name_at].contains("path") {
            if let Some(read) = kept.take() {
                kept_text = read()?;
            }
            let values = PATH_ATTR.findall(kept_text.get(head..name_at).unwrap_or(""));
            attr = values.last().cloned();
        }
        out.push((m.g(1).to_string(), names, attr));
    }
    Ok(out)
}

/// Where `part`, a slice of `text` (a group a match holds), starts in it.
fn offset(text: &str, part: &str) -> usize {
    part.as_ptr() as usize - text.as_ptr() as usize
}

/// The files a walk may read: a set of paths of a corpus.
pub struct Tree<'c> {
    corpus: &'c Corpus,
    paths: BTreeSet<String>,
}

impl<'c> Tree<'c> {
    pub fn new(corpus: &'c Corpus, paths: impl IntoIterator<Item = String>) -> Self {
        Tree {
            corpus,
            paths: paths.into_iter().collect(),
        }
    }

    /// Every file of the corpus.
    pub fn whole(corpus: &'c Corpus) -> Self {
        Tree::new(corpus, corpus.files().iter().map(|f| f.path().to_string()))
    }

    fn has(&self, path: &str) -> bool {
        self.paths.contains(path)
    }

    fn file(&self, path: &str) -> Result<&'c wz_corpus::SourceFile, String> {
        self.corpus
            .file(path)
            .ok_or_else(|| format!("{path}: no such file"))
    }

    fn source(&self, path: &str) -> Result<&'c str, String> {
        self.file(path)?.text().map_err(|e| e.to_string())
    }

    fn blanked(&self, path: &str) -> Result<&'c str, String> {
        self.file(path)?
            .stripped(Literals::Blank)
            .map_err(|e| e.to_string())
    }

    fn kept(&self, path: &str) -> Result<&'c str, String> {
        self.file(path)?
            .stripped(Literals::Keep)
            .map_err(|e| e.to_string())
    }
}

/// The modules of the population by path, each as its text with comments and literal bodies
/// blanked.
pub type Population<'c> = BTreeMap<String, &'c str>;

/// The population of the files at `paths`, read from the tree.
pub fn population<'c>(tree: &Tree<'c>, paths: &[String]) -> Result<Population<'c>, String> {
    paths
        .iter()
        .map(|path| Ok((path.clone(), tree.blanked(path)?)))
        .collect()
}

/// Whether outer attributes hold a `cfg` that names `test` other than as `not(test)`.
fn under_test_cfg(attrs: &str) -> bool {
    CFG_ATTR
        .findall(attrs)
        .iter()
        .any(|predicate| TEST_WORD.is_match(&NOT_TEST.sub_str(predicate, "")))
}

/// Each outermost inline module of a file that a `cfg` naming `test` compiles only into a
/// test build, found in the file's text with comments and literal bodies blanked: the inline
/// modules that hold it and its own name, outermost first, and its span with the attributes on
/// it.
fn inline_test_modules(text: &str) -> Vec<(Vec<String>, usize, usize)> {
    let inline: Vec<(usize, usize, &str)> = INLINE_MOD
        .finditer(text)
        .iter()
        .map(|m| (m.start(), span_end(text, m.end() - 1), m.g(1)))
        .collect();
    let mut taken: Vec<(usize, usize)> = Vec::new();
    let mut out = Vec::new();
    for &(start, end, name) in &inline {
        if taken.iter().any(|&(a, b)| a < start && start < b) {
            continue;
        }
        // The script looks for a visibility in the 40 characters before the keyword.
        let window = text[..start]
            .char_indices()
            .rev()
            .nth(39)
            .map_or(0, |(i, _)| i);
        let vis = VIS_TAIL.search_in(text, window, start);
        let head = attrs_before(text, vis.map_or(start, |m| m.start()));
        let attrs = &text[head..start];
        if !under_test_cfg(attrs) {
            continue;
        }
        taken.push((start, end));
        if INTERPRETED.is_match(attrs) {
            continue;
        }
        let mut chain: Vec<String> = inline
            .iter()
            .filter(|&&(a, b, _)| a < start && start < b)
            .map(|&(_, _, n)| n.to_string())
            .collect();
        chain.push(name.to_string());
        out.push((chain, head, end));
    }
    out
}

/// The inline test modules of the product files of the covered crates, by their path: the
/// file's, then each inline module's name, joined by `INLINE_SEP`.
fn inline_files<'c>(tree: &Tree<'c>, crates: &[String]) -> Result<Population<'c>, String> {
    let mut out = Population::new();
    for path in &tree.paths {
        let krate = owner(path, crates);
        if !crates.contains(&krate) || !path.ends_with(".rs") || is_test_path(below(path, &krate)) {
            continue;
        }
        let source = tree.source(path)?;
        if !source.contains("test") || !INLINE_MOD.is_match(source) {
            continue;
        }
        let text = tree.blanked(path)?;
        for (chain, head, end) in inline_test_modules(text) {
            let module = format!("{path}{INLINE_SEP}{}", chain.join(INLINE_SEP));
            out.insert(module, &text[head..end]);
        }
    }
    Ok(out)
}

/// A place: the root of the target that reaches a file, and its module there.
pub type Placement = (String, ModPath);

/// The places of every file the module trees of the targets reach, by path.
pub fn placements(
    tree: &Tree,
    crates: &[String],
    roots: &[String],
) -> Result<BTreeMap<String, Vec<Placement>>, String> {
    let mut starts: BTreeSet<String> = roots.iter().cloned().collect();
    for path in &tree.paths {
        let krate = owner(path, crates);
        if path.ends_with(".rs") && TARGET_ROOT.match_(below(path, &krate)).is_some() {
            starts.insert(path.clone());
        }
    }
    let mut found: BTreeMap<String, BTreeSet<Placement>> = BTreeMap::new();
    // The modules each file already is in a target: a file that would be in one of them again,
    // or below one of them (a `#[path]` that leads back up its own tree), is not walked twice.
    let mut seen: HashMap<(String, String), Vec<ModPath>> = HashMap::new();
    let mut decls: HashMap<String, Vec<Decl>> = HashMap::new();
    let mut stack: Vec<(String, String, ModPath, bool)> = starts
        .iter()
        .filter(|root| tree.has(root))
        .map(|root| (root.clone(), root.clone(), vec!["crate".to_string()], true))
        .collect();
    while let Some((path, unit, module, owns)) = stack.pop() {
        let been = seen.entry((unit.clone(), path.clone())).or_default();
        if been.iter().any(|m| module.starts_with(m)) {
            continue;
        }
        been.push(module.clone());
        found
            .entry(path.clone())
            .or_default()
            .insert((unit.clone(), module.clone()));
        if !decls.contains_key(&path) {
            let source = tree.source(&path)?;
            let text = tree.blanked(&path)?;
            let listed = declared(source, text, || tree.kept(&path))?;
            decls.insert(path.clone(), listed);
        }
        let here = py::dirname(&path);
        let own = if owns {
            here.clone()
        } else {
            let base = py::basename(&path);
            py::join(&here, &base[..base.len() - ".rs".len()])
        };
        for (name, inline, attr) in &decls[&path] {
            let candidates: Vec<(String, bool)> = match attr {
                Some(attr) => {
                    let base = if inline.is_empty() {
                        here.clone()
                    } else {
                        join_all(&own, inline)
                    };
                    vec![(py::normpath(&py::join(&base, attr)), true)]
                }
                None => {
                    let base = join_all(&own, inline);
                    vec![
                        (py::join(&base, &format!("{name}.rs")), false),
                        (join_all(&base, &[name.clone(), "mod.rs".to_string()]), true),
                    ]
                }
            };
            for (candidate, child_owns) in candidates {
                if tree.has(&candidate) {
                    let mut child = module.clone();
                    child.extend(inline.iter().cloned());
                    child.push(name.clone());
                    stack.push((candidate, unit.clone(), child, child_owns));
                    break;
                }
            }
        }
    }
    Ok(found
        .into_iter()
        .map(|(path, places)| (path, places.into_iter().collect()))
        .collect())
}

/// `posixpath.join(base, *parts)`.
fn join_all(base: &str, parts: &[String]) -> String {
    parts
        .iter()
        .fold(base.to_string(), |acc, p| py::join(&acc, p))
}

/// The text cut at each comma outside braces; empty parts dropped.
fn split_top(text: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut depth = 0i64;
    let mut cur = String::new();
    for ch in text.chars() {
        if ch == '{' {
            depth += 1;
        } else if ch == '}' {
            depth -= 1;
        }
        if ch == ',' && depth == 0 {
            parts.push(std::mem::take(&mut cur));
        } else {
            cur.push(ch);
        }
    }
    parts.push(cur);
    parts
        .into_iter()
        .filter(|p| !py::strip(p).is_empty())
        .collect()
}

/// `[seg for seg in re.sub(r"\s+", "", text).split("::") if seg]`.
fn segments(text: &str) -> Vec<String> {
    SPACES
        .sub_str(text, "")
        .split("::")
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

/// The paths a use tree names, each as its segments; a rename keeps the path it renames.
pub fn expand_use(tree: &str) -> Vec<Vec<String>> {
    let tree = py::strip(tree);
    let Some(brace) = tree.find('{') else {
        let path = RENAME.sub_str(tree, "");
        return vec![segments(&path)];
    };
    let prefix = segments(&tree[..brace]);
    // `tree[brace + 1:tree.rfind("}")]`: with no `}` the slice ends before the last character.
    let close = tree
        .rfind('}')
        .unwrap_or_else(|| tree.char_indices().next_back().map_or(0, |(i, _)| i));
    let inner = tree.get(brace + 1..close).unwrap_or("");
    let mut out = Vec::new();
    for part in split_top(inner) {
        for sub in expand_use(&part) {
            if sub == ["self"] {
                out.push(prefix.clone());
            } else {
                let mut path = prefix.clone();
                path.extend(sub);
                out.push(path);
            }
        }
    }
    out
}

/// One file of the population, as the reach reads it.
struct Module<'c> {
    text: &'c str,
    items: BTreeMap<String, Vec<(usize, usize)>>,
    mods: Vec<(usize, usize)>,
}

impl<'c> Module<'c> {
    fn new(text: &'c str) -> Self {
        Module {
            text,
            items: items_of(text),
            mods: inline_mods(text),
        }
    }
}

/// The modules of the population one target holds, each by its module path: the index of the
/// population's module.
type Units = BTreeMap<String, HashMap<ModPath, usize>>;

/// A module of the population where one target puts it.
struct Place {
    pop: usize,
    unit: String,
    module: ModPath,
    /// A path in code that starts at a file module this one declares.
    child_path: Option<Re>,
    imports: Vec<(ModPath, String)>,
}

/// The module of the population and the item a path names from a file that is the module
/// `at`, `depth` inline modules deep; None for a path that stays in its file or leaves the
/// population.
fn resolve(
    segs: &[String],
    at: &[String],
    depth: usize,
    modules: &HashMap<ModPath, usize>,
) -> Option<(ModPath, String)> {
    let head = segs.first()?;
    let (base, rest): (Vec<String>, &[String]) = if head == "crate" {
        (vec!["crate".to_string()], &segs[1..])
    } else if head == "super" {
        let k = segs.iter().take_while(|s| *s == "super").count();
        if k <= depth {
            return None;
        }
        let up = k - depth;
        if up >= at.len() {
            return None;
        }
        (at[..at.len() - up].to_vec(), &segs[k..])
    } else if depth > 0 {
        return None;
    } else if head == "self" {
        (at.to_vec(), &segs[1..])
    } else {
        let mut child = at.to_vec();
        child.push(head.clone());
        if modules.contains_key(&child) {
            (at.to_vec(), segs)
        } else {
            return None;
        }
    };
    for n in (0..rest.len()).rev() {
        let mut module = base.clone();
        module.extend(rest[..n].iter().cloned());
        if modules.contains_key(&module) {
            return Some((module, rest[n].clone()));
        }
    }
    None
}

/// What the imports and paths of a span of a file take from other modules of the population
/// placed in its target.
fn refs_in(
    place: &Place,
    module: &Module,
    modules: &HashMap<ModPath, usize>,
    a: usize,
    b: usize,
) -> Vec<(ModPath, String)> {
    let mut out = Vec::new();
    let part = &module.text[a..b];
    for m in USE_DECL.finditer(part) {
        let depth = depth_at(&module.mods, a + m.start());
        for segs in expand_use(m.g(1)) {
            if let Some(hit) = resolve(&segs, &place.module, depth, modules) {
                out.push(hit);
            }
        }
    }
    for pattern in [Some(&*PATH_EXPR), place.child_path.as_ref()]
        .into_iter()
        .flatten()
    {
        for m in pattern.finditer(part) {
            let segs: Vec<String> = m.g(1).split("::").map(str::to_string).collect();
            let depth = depth_at(&module.mods, a + m.start());
            if let Some(hit) = resolve(&segs, &place.module, depth, modules) {
                out.push(hit);
            }
        }
    }
    out
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn is_ident(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Every identifier a text refers to: not as a method, nor as a later segment of a path. This is
/// the script's `(?<![A-Za-z0-9_:])(?<![^.]\.)([A-Za-z_][A-Za-z0-9_]*)` read by hand: the
/// pattern is ASCII, so a byte decides each step, and a start the lookbehinds refuse only moves
/// the search into the identifier, where the first lookbehind refuses every later start.
fn referred(text: &str) -> HashSet<&str> {
    let bytes = text.as_bytes();
    let mut found = HashSet::new();
    let mut i = 0;
    while i < bytes.len() {
        if !is_ident_start(bytes[i]) {
            i += 1;
            continue;
        }
        let before = i.checked_sub(1).map(|j| bytes[j]);
        let refused = before.is_some_and(|b| is_ident(b) || b == b':')
            || (before == Some(b'.') && i >= 2 && bytes[i - 2] != b'.');
        if refused {
            i += 1;
            continue;
        }
        let mut end = i + 1;
        while end < bytes.len() && is_ident(bytes[end]) {
            end += 1;
        }
        found.insert(&text[i..end]);
        i = end;
    }
    found
}

/// The names a text refers to, of `names`: not as a method, nor as a later segment of a path.
fn named(text: &str, refs: &HashSet<&str>, names: &BTreeSet<&str>) -> BTreeSet<String> {
    if names.is_empty() {
        return BTreeSet::new();
    }
    let ident = |n: &str| {
        let b = n.as_bytes();
        !b.is_empty() && is_ident_start(b[0]) && b.iter().all(|c| is_ident(*c))
    };
    let mut found: BTreeSet<String> = names
        .iter()
        .filter(|n| ident(n) && refs.contains(**n))
        .map(|n| n.to_string())
        .collect();
    let mut other: Vec<&str> = names.iter().copied().filter(|n| !ident(n)).collect();
    if !other.is_empty() {
        other.sort_by(|a, b| b.chars().count().cmp(&a.chars().count()).then(a.cmp(b)));
        let alternatives: Vec<String> = other.iter().map(|n| pyre::escape(n)).collect();
        let pattern = Re::new(
            &format!(
                r"(?<![A-Za-z0-9_:])(?<![^.]\.)({})\b",
                alternatives.join("|")
            ),
            pyre::NONE,
        );
        found.extend(pattern.findall(text));
    }
    found
}

/// The references with each glob replaced by the items of its module the text refers to, and
/// every name no item of its module carries dropped.
fn taken(
    refs: Vec<(ModPath, String)>,
    text: &str,
    names: &HashSet<&str>,
    modules: &HashMap<ModPath, usize>,
    pops: &[Module],
) -> Vec<(ModPath, String)> {
    let mut out = Vec::new();
    for (module, item) in refs {
        let items = &pops[modules[&module]].items;
        if item == "*" {
            let all: BTreeSet<&str> = items.keys().map(String::as_str).collect();
            for n in named(text, names, &all) {
                out.push((module.clone(), n));
            }
        } else if items.contains_key(&item) {
            out.push((module, item));
        }
    }
    out
}

/// The covered crates given, or for a population given alone, the directory below `crates/`
/// of each of its files.
fn known_crates<'a>(
    files: impl IntoIterator<Item = &'a String>,
    crates: Option<&[String]>,
) -> Vec<String> {
    match crates {
        Some(crates) => {
            let mut out = crates.to_vec();
            out.sort();
            out
        }
        None => files
            .into_iter()
            .map(|path| owner(path, &[]))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect(),
    }
}

/// The sources each module of the population reaches, by path. `tree` is every file the walk
/// of the targets may read, `crates` the covered ones and `roots` the target paths the
/// manifests name.
pub fn reach_of(
    files: &Population,
    tree: &Tree,
    crates: Option<&[String]>,
    roots: &[String],
) -> Result<BTreeMap<String, Vec<&'static str>>, String> {
    let known = known_crates(files.keys(), crates);
    let sorted: Vec<&String> = files.keys().collect();
    let pops: Vec<Module> = files.values().copied().map(Module::new).collect();
    let walked = placements(tree, &known, roots)?;

    // A place the walk found comes before one read from a path, so a file placed by its path
    // alone never takes the module of one a declaration placed.
    let mut units: Units = BTreeMap::new();
    let mut spots: Vec<(usize, String, ModPath)> = Vec::new();
    for walk in [true, false] {
        for (pop, path) in sorted.iter().enumerate() {
            let found: Vec<Placement> = if walk {
                walked.get(*path).cloned().unwrap_or_default()
            } else if walked.contains_key(*path) {
                Vec::new()
            } else {
                derived_place(path, &owner(path, &known), tree)
                    .into_iter()
                    .collect()
            };
            for (unit, module) in found {
                let claimed = *units
                    .entry(unit.clone())
                    .or_default()
                    .entry(module.clone())
                    .or_insert(pop);
                if claimed == pop {
                    spots.push((pop, unit, module));
                }
            }
        }
    }
    let mut places: Vec<Place> = Vec::new();
    for (pop, unit, module) in spots {
        let modules = &units[&unit];
        let n = module.len();
        let children: BTreeSet<&String> = modules
            .keys()
            .filter(|m| m.len() == n + 1 && m[..n] == module[..])
            .map(|m| &m[n])
            .collect();
        let child_path = (!children.is_empty()).then(|| {
            let alternatives: Vec<String> = children.iter().map(|c| pyre::escape(c)).collect();
            Re::new(
                &format!(
                    r"(?<![A-Za-z0-9_:.])((?:{})(?:::{IDENT})+)",
                    alternatives.join("|")
                ),
                pyre::NONE,
            )
        });
        let mut place = Place {
            pop,
            unit,
            module,
            child_path,
            imports: Vec::new(),
        };
        let module = &pops[pop];
        let refs = refs_in(&place, module, modules, 0, module.text.len());
        place.imports = taken(refs, module.text, &referred(module.text), modules, &pops);
        places.push(place);
    }

    type Key = (String, ModPath, String);
    let mut keys: HashMap<Key, usize> = HashMap::new();
    let mut reach: Vec<Sources> = Vec::new();
    let mut edges: Vec<Vec<Key>> = Vec::new();
    for place in &places {
        let module = &pops[place.pop];
        let modules = &units[&place.unit];
        let imported: BTreeSet<&str> = place.imports.iter().map(|(_, i)| i.as_str()).collect();
        for (name, spans) in &module.items {
            let key = (place.unit.clone(), place.module.clone(), name.clone());
            let text = spans
                .iter()
                .map(|(a, b)| &module.text[*a..*b])
                .collect::<Vec<_>>()
                .join("\n");
            let refs = referred(&text);
            let mut out: BTreeSet<Key> = BTreeSet::new();
            for (a, b) in spans {
                let hits = refs_in(place, module, modules, *a, *b);
                for (m, i) in taken(hits, &text, &refs, modules, &pops) {
                    out.insert((place.unit.clone(), m, i));
                }
            }
            let others: BTreeSet<&str> = module
                .items
                .keys()
                .map(String::as_str)
                .filter(|n| n != name)
                .collect();
            for n in named(&text, &refs, &others) {
                out.insert((place.unit.clone(), place.module.clone(), n));
            }
            let refer = named(&text, &refs, &imported);
            for (m, i) in &place.imports {
                if refer.contains(i) {
                    out.insert((place.unit.clone(), m.clone(), i.clone()));
                }
            }
            out.remove(&key);
            let at = *keys.entry(key).or_insert_with(|| {
                reach.push(0);
                edges.push(Vec::new());
                reach.len() - 1
            });
            reach[at] = direct(&text);
            edges[at] = out.into_iter().collect();
        }
    }
    let edges: Vec<Vec<usize>> = edges
        .into_iter()
        .map(|out| out.iter().filter_map(|k| keys.get(k).copied()).collect())
        .collect();
    let mut changed = true;
    while changed {
        changed = false;
        for (at, out) in edges.iter().enumerate() {
            for &other in out {
                let more = reach[other] & !reach[at];
                if more != 0 {
                    reach[at] |= more;
                    changed = true;
                }
            }
        }
    }

    let mut result = BTreeMap::new();
    for (pop, path) in sorted.iter().enumerate() {
        let mut got = of_module(pops[pop].text);
        for place in places.iter().filter(|p| p.pop == pop) {
            for (module, item) in &place.imports {
                let key = (place.unit.clone(), module.clone(), item.clone());
                if let Some(at) = keys.get(&key) {
                    got |= reach[*at];
                }
            }
        }
        result.insert((*path).clone(), source_names(got));
    }
    Ok(result)
}

/// A row of the table: path, kind, sources, reason.
type Row = (String, String, String, String);

/// The first `n` characters of a text.
fn head_chars(text: &str, n: usize) -> String {
    text.chars().take(n).collect()
}

/// The rows of the table, and a finding for each line that could not be read as one.
fn parse_table(text: &str) -> (Vec<Row>, Vec<String>) {
    let mut rows = Vec::new();
    let mut bad = Vec::new();
    let mut header_seen = false;
    for line in py::splitlines(text) {
        if py::strip(line).is_empty() || line.starts_with('#') {
            continue;
        }
        let cells: Vec<&str> = line.split('\t').map(py::strip).collect();
        if !header_seen {
            header_seen = true;
            if cells != HEADER {
                bad.push(format!(
                    "the table's header is not {} (tab-separated): {}",
                    HEADER.join(" | "),
                    head_chars(py::strip(line), 120)
                ));
            }
            continue;
        }
        if cells.len() != HEADER.len() {
            bad.push(format!(
                "a row not read as {} tab-separated cells: {}",
                HEADER.len(),
                head_chars(py::strip(line), 120)
            ));
            continue;
        }
        rows.push((
            cells[0].to_string(),
            cells[1].to_string(),
            cells[2].to_string(),
            cells[3].to_string(),
        ));
    }
    (rows, bad)
}

/// What [`judge`] counts of what is placed.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub crates: usize,
    pub modules: usize,
    pub placed: usize,
    pub unit: usize,
    pub rows: usize,
    pub pending: usize,
    pub system: usize,
}

/// Every finding of a population against the table's text, and the counts of what is placed;
/// [`LostSubject`] for a population or a table that reads as empty.
pub fn judge(
    files: &Population,
    table_text: &str,
    tree: &Tree,
    crates: Option<&[String]>,
    roots: &[String],
) -> Result<Result<(Vec<String>, Counts), LostSubject>, String> {
    let (rows, mut found) = parse_table(table_text);
    if files.is_empty() || rows.is_empty() {
        return Ok(Err(LostSubject(format!(
            "read {} test module(s) and {} table row(s); the gate lost its subject and must not \
             pass over an empty population",
            files.len(),
            rows.len()
        ))));
    }
    let known = known_crates(files.keys(), crates);
    let reach = reach_of(files, tree, Some(&known), roots)?;
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    for (path, ..) in &rows {
        *seen.entry(path).or_default() += 1;
    }
    for (path, sources) in &reach {
        if !sources.is_empty() && !seen.contains_key(path.as_str()) && !in_place(path, &known) {
            found.push(format!(
                "`{path}` reaches {} and has no row: move it to the simulated world, or to its \
                 crate's `{PLACE}` where the host is its subject",
                sources.join(", ")
            ));
        }
    }
    for (path, n) in &seen {
        if *n > 1 {
            found.push(format!("`{path}` has {n} rows; give it one"));
        }
        if in_place(path, &known) {
            found.push(format!(
                "`{path}` is of the system layer by its place: take its row out"
            ));
        }
        if !reach.contains_key(*path) {
            found.push(format!(
                "`{path}` has a row but is not a tracked test module of a crate under crates/"
            ));
        }
    }
    let names: Vec<&str> = SOURCES.iter().map(|(name, _)| *name).collect();
    for (path, kind, cell, reason) in &rows {
        if !KINDS.contains(&kind.as_str()) {
            found.push(format!(
                "`{path}`: kind `{kind}` is not one of {}",
                KINDS.join(", ")
            ));
        }
        if reason.is_empty() {
            found.push(format!("`{path}`: a row with no reason"));
        }
        let declared: Vec<&str> = cell
            .split(',')
            .map(py::strip)
            .filter(|s| !s.is_empty())
            .collect();
        let unknown = declared.iter().any(|s| !names.contains(s));
        if unknown || declared.is_empty() {
            found.push(format!(
                "`{path}`: sources `{cell}` are not a list of {}",
                names.join(", ")
            ));
        }
        let Some(reached) = reach.get(path) else {
            continue;
        };
        let stale: Vec<&str> = declared
            .iter()
            .copied()
            .filter(|s| names.contains(s) && !reached.contains(s))
            .collect();
        if !stale.is_empty() {
            found.push(format!(
                "`{path}` no longer reaches {}: take it out of the row, and the row out once the \
                 module reaches nothing",
                stale.join(", ")
            ));
        }
        let missing: Vec<&str> = reached
            .iter()
            .copied()
            .filter(|s| !declared.contains(s))
            .collect();
        if !missing.is_empty() {
            found.push(format!(
                "`{path}` reaches {}, which its row does not declare",
                missing.join(", ")
            ));
        }
    }
    let counts = Counts {
        crates: reach
            .keys()
            .map(|path| owner(path, &known))
            .collect::<HashSet<_>>()
            .len(),
        modules: reach.len(),
        placed: reach.keys().filter(|path| in_place(path, &known)).count(),
        unit: reach
            .iter()
            .filter(|(path, sources)| sources.is_empty() && !in_place(path, &known))
            .count(),
        rows: rows.len(),
        pending: rows.iter().filter(|r| r.1 == "pending").count(),
        system: rows.iter().filter(|r| r.1 == "system").count(),
    };
    Ok(Ok((found, counts)))
}

/// A table row for each module that reaches a source and has none, by path.
pub fn census_rows(
    reach: &BTreeMap<String, Vec<&'static str>>,
    table_text: &str,
    crates: &[String],
) -> Vec<String> {
    let (rows, _) = parse_table(table_text);
    let have: HashSet<&str> = rows.iter().map(|r| r.0.as_str()).collect();
    let mut out = Vec::new();
    for (path, sources) in reach {
        if !sources.is_empty() && !have.contains(path.as_str()) && !in_place(path, crates) {
            let kind = if SYSTEM_CRATES.contains(&owner(path, crates).as_str()) {
                "system"
            } else {
                "pending"
            };
            out.push([path.as_str(), kind, &sources.join(","), CENSUS_REASON].join("\t"));
        }
    }
    out
}

/// Whether a module of the population is a lib test module: one below its crate's `src/`, a file
/// or an inline module of a product file.
fn in_lib(path: &str, crates: &[String]) -> bool {
    below(path, &owner(path, crates)).starts_with("src/")
}

/// The lines of each lib test module outside the harness that read the wall clock or sleep, by
/// path, for the modules with any.
pub fn clock_lines(files: &Population, crates: &[String]) -> BTreeMap<String, usize> {
    files
        .iter()
        .filter(|(path, _)| in_lib(path, crates) && !HARNESS.contains(&path.as_str()))
        .map(|(path, text)| {
            let lines = py::splitlines(text)
                .into_iter()
                .filter(|line| CLOCK_LINE.is_match(line))
                .count();
            (path.clone(), lines)
        })
        .filter(|(_, lines)| *lines > 0)
        .collect()
}

/// Every finding of the lib test modules' clock lines against the ratchet's text: the lines each
/// module has (`clock_lines`) and the lib test modules there are (`modules`).
pub fn judge_clock(
    lines: &BTreeMap<String, usize>,
    modules: &BTreeSet<&str>,
    table_text: &str,
) -> Vec<String> {
    let mut found = Vec::new();
    let mut rows: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    let mut header_seen = false;
    for line in py::splitlines(table_text) {
        if py::strip(line).is_empty() || line.starts_with('#') {
            continue;
        }
        let cells: Vec<&str> = line.split('\t').map(py::strip).collect();
        if !header_seen {
            header_seen = true;
            if cells != CLOCK_HEADER {
                found.push(format!(
                    "the ratchet's header is not {} (tab-separated): {}",
                    CLOCK_HEADER.join(" | "),
                    head_chars(py::strip(line), 120)
                ));
            }
            continue;
        }
        match (cells.as_slice(), cells.get(1).map(|n| n.parse::<usize>())) {
            ([path, _], Some(Ok(n))) => rows.entry(path.to_string()).or_default().push(n),
            _ => found.push(format!(
                "a ratchet row not read as a path and a count of lines: {}",
                head_chars(py::strip(line), 120)
            )),
        }
    }
    for (path, held) in &rows {
        if held.len() > 1 {
            found.push(format!(
                "`{path}` has {} ratchet rows; give it one",
                held.len()
            ));
            continue;
        }
        let row = held[0];
        if HARNESS.contains(&path.as_str()) {
            found.push(format!(
                "`{path}` is the tests' harness, which reads the clock for the rest and has no row"
            ));
            continue;
        }
        if row == 0 {
            found.push(format!("`{path}`: a ratchet row of 0 lines; take it out"));
            continue;
        }
        if !modules.contains(path.as_str()) {
            found.push(format!(
                "`{path}` has a ratchet row but is not a lib test module of a crate under crates/"
            ));
            continue;
        }
        let has = lines.get(path).copied().unwrap_or(0);
        if has > row {
            found.push(format!(
                "`{path}` reads the wall clock or sleeps on {has} line(s), past its row's {row}: \
                 a wait of the host's goes to the guard (`stall::until`), a count to the \
                 simulated world"
            ));
        } else if has == 0 {
            found.push(format!(
                "`{path}` no longer reads the wall clock or sleeps: take its ratchet row out"
            ));
        } else if has < row {
            found.push(format!(
                "`{path}` reads the wall clock or sleeps on {has} line(s), under its row's {row}: \
                 lower the row to {has}"
            ));
        }
    }
    for (path, has) in lines {
        if !rows.contains_key(path) {
            found.push(format!(
                "`{path}` reads the wall clock or sleeps on {has} line(s) and has no ratchet row: \
                 a wait of the host's goes to the guard (`stall::until`), a count to the \
                 simulated world"
            ));
        }
    }
    found
}

/// What the script's `tracked` reads: the population, the paths the walk may read, the covered
/// crates and the target paths their manifests name.
pub(crate) struct Tracked<'c> {
    pub(crate) files: Population<'c>,
    pub(crate) tree: Tree<'c>,
    pub(crate) crates: Vec<String>,
    pub(crate) roots: Vec<String>,
}

pub(crate) fn tracked(corpus: &Corpus) -> Result<Tracked<'_>, String> {
    let paths: Vec<&str> = corpus
        .entries()
        .iter()
        .filter(|(path, entry)| entry.is_blob() && path.starts_with("crates/"))
        .map(|(path, _)| path.as_str())
        .collect();
    let mut manifests: Vec<(&str, &str)> = Vec::new();
    for path in &paths {
        if path.ends_with("/Cargo.toml") {
            let text = corpus.text(path).map_err(|e| e.to_string())?.unwrap_or("");
            manifests.push((path, text));
        }
    }
    let crates = covered_crates(manifests.iter().copied());
    let covered: HashSet<&str> = crates.iter().map(String::as_str).collect();
    let rust: Vec<String> = paths
        .iter()
        .filter(|p| p.ends_with(".rs"))
        .map(|p| p.to_string())
        .collect();
    let tree = Tree::new(corpus, rust);
    let tests: Vec<String> = tree
        .paths
        .iter()
        .filter(|path| {
            let krate = owner(path, &crates);
            covered.contains(krate.as_str()) && is_test_path(below(path, &krate))
        })
        .cloned()
        .collect();
    let mut files = population(&tree, &tests)?;
    files.extend(inline_files(&tree, &crates)?);
    let roots: BTreeSet<String> = manifests
        .iter()
        .filter(|(manifest, _)| covered.contains(py::dirname(manifest).as_str()))
        .flat_map(|(manifest, text)| {
            let dir = py::dirname(manifest);
            target_paths(text)
                .into_iter()
                .map(move |target| py::normpath(&py::join(&dir, &target)))
        })
        .collect();
    Ok(Tracked {
        files,
        tree,
        crates,
        roots: roots.into_iter().collect(),
    })
}

fn failed(message: impl std::fmt::Display) -> Report {
    Report::refused(format!("deterministic-test-layer: FAIL -- {message}"))
}

fn check(corpus: &Corpus) -> Report {
    let table = match corpus.text(TABLE) {
        Ok(Some(text)) => text,
        Ok(None) => return failed(format!("{TABLE} is missing")),
        Err(e) => return failed(e),
    };
    let t = match tracked(corpus) {
        Ok(t) => t,
        Err(e) => return failed(e),
    };
    let clock_table = match corpus.text(CLOCK_TABLE) {
        Ok(Some(text)) => text,
        Ok(None) => return failed(format!("{CLOCK_TABLE} is missing")),
        Err(e) => return failed(e),
    };
    let (mut found, counts) = match judge(&t.files, table, &t.tree, Some(&t.crates), &t.roots) {
        Ok(Ok(judged)) => judged,
        Ok(Err(LostSubject(message))) | Err(message) => return failed(message),
    };
    let clock = clock_lines(&t.files, &t.crates);
    let lib: BTreeSet<&str> = t
        .files
        .keys()
        .filter(|path| in_lib(path, &t.crates))
        .map(String::as_str)
        .collect();
    found.extend(judge_clock(&clock, &lib, clock_table));
    let mut report = Report::default();
    if !found.is_empty() {
        report.code = 1;
        report.err(
            "deterministic-test-layer: FAIL -- a test module is outside the layer its table says:",
        );
        for f in &found {
            report.err(format!("  - {f}"));
        }
        report.err(format!(
            "  The layer rule and the table are docs/deterministic-tests.md sections 4 and 5; a \
             module moved to the simulated world takes its row out of {TABLE}."
        ));
        report.err(format!(
            "  The ratchet of the wall clock's lines is {CLOCK_TABLE} \
             (docs/deterministic-tests/counting-tests.md section 5): a module's row only falls."
        ));
        return report;
    }
    report.out(format!(
        "deterministic-test-layer: ok -- {} test module(s) of {} crate(s): {} in the unit layer, \
         {} in a crate's {PLACE}, {} system-layer row(s) ({} pending a move to the simulated world, {} whose subject is \
         the host); {} line(s) of {} lib test module(s) read the wall clock or sleep, under the \
         ratchet",
        counts.modules,
        counts.crates,
        counts.unit,
        counts.placed,
        counts.rows,
        counts.pending,
        counts.system,
        clock.values().sum::<usize>(),
        clock.len()
    ));
    report
}

fn print_census(corpus: &Corpus) -> Report {
    let t = match tracked(corpus) {
        Ok(t) => t,
        Err(e) => return failed(e),
    };
    if t.files.is_empty() {
        return failed("read no test module; the census lost its subject");
    }
    let text = match corpus.text(TABLE) {
        Ok(text) => text.unwrap_or(""),
        Err(e) => return failed(e),
    };
    let reach = match reach_of(&t.files, &t.tree, Some(&t.crates), &t.roots) {
        Ok(reach) => reach,
        Err(e) => return failed(e),
    };
    let lines = census_rows(&reach, text, &t.crates);
    let mut report = Report::default();
    for line in &lines {
        report.out(line);
    }
    report.err(format!(
        "deterministic-test-layer: {} row(s) for module(s) that reach a source and have none in \
         {TABLE}",
        lines.len()
    ));
    report
}

/// A value a selftest compares, written as Python's `repr` writes it.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Py {
    None,
    Bool(bool),
    Str(String),
    List(Vec<Py>),
    Tuple(Vec<Py>),
}

impl Py {
    fn s(text: &str) -> Py {
        Py::Str(text.to_string())
    }

    fn strs<S: AsRef<str>>(items: &[S]) -> Py {
        Py::List(items.iter().map(|s| Py::s(s.as_ref())).collect())
    }

    fn module(module: &[String]) -> Py {
        Py::Tuple(module.iter().map(|s| Py::s(s)).collect())
    }

    fn placement((unit, module): &Placement) -> Py {
        Py::Tuple(vec![Py::s(unit), Py::module(module)])
    }

    fn repr(&self) -> String {
        match self {
            Py::None => "None".to_string(),
            Py::Bool(b) => if *b { "True" } else { "False" }.to_string(),
            Py::Str(s) => py::py_repr_str(s),
            Py::List(items) => format!(
                "[{}]",
                items.iter().map(Py::repr).collect::<Vec<_>>().join(", ")
            ),
            Py::Tuple(items) if items.len() == 1 => format!("({},)", items[0].repr()),
            Py::Tuple(items) => format!(
                "({})",
                items.iter().map(Py::repr).collect::<Vec<_>>().join(", ")
            ),
        }
    }
}

/// One expectation of the selftest: its name, what was got and what is wanted.
type Case = (&'static str, Py, Py);

const ROOT_FIXTURE: &str = "use std::time::Instant;

pub(crate) fn host_open() -> u32 {
    let _ = Instant::now();
    0
}

fn plain() -> u32 {
    1
}

fn through_plain() -> u32 {
    host_open() + plain()
}

struct Stand;

impl Stand {
    fn start() {
        std::thread::spawn(|| {});
    }
}

mod unit;
";

const FIXTURE_CRATE: &str = "crates/wz-capi-coop/";

fn fixtures() -> Vec<(&'static str, &'static str)> {
    vec![
        ("src/tests.rs", ROOT_FIXTURE),
        (
            "src/tests/unit.rs",
            "use super::plain;\n\n#[test]\nfn t() {\n    let _ = plain();\n}\n",
        ),
        (
            "src/tests/clocked.rs",
            "#[test]\nfn t() {\n    let _ = std::time::Instant::now();\n}\n",
        ),
        (
            "src/tests/through.rs",
            "use super::host_open;\n\n#[test]\nfn t() {\n    host_open();\n}\n",
        ),
        (
            "src/tests/chained.rs",
            "use super::through_plain;\n\nfn t() {\n    through_plain();\n}\n",
        ),
        (
            "src/tests/typed.rs",
            "use super::Stand;\n\nfn t() {\n    Stand::start();\n}\n",
        ),
        (
            "src/tests/nested.rs",
            "mod inner {\n    use super::super::host_open;\n\n    fn t() {\n        host_open();\n    }\n}\n",
        ),
        (
            "src/tests/own.rs",
            "fn here() {}\n\nmod inner {\n    use super::*;\n\n    fn t() {\n        here();\n    }\n}\n",
        ),
        (
            "src/tests/pathed.rs",
            "fn t() {\n    super::host_open();\n}\n",
        ),
        (
            "src/tests/quoted.rs",
            "// Instant::now() in prose\n#[test]\nfn t() {\n    let _ = \"std::thread::spawn\";\n}\n",
        ),
        (
            "src/tests/variant.rs",
            "fn t() {\n    let _ = (crate::Framing::TcpStream, crate::Framing::UdpSocket);\n}\n",
        ),
        (
            "tests/integration.rs",
            "use std::net::UdpSocket;\n\nfn t(_: &UdpSocket) {\n    let _ = std::net::TcpStream::connect;\n}\n",
        ),
        (
            "tests/qualified.rs",
            "fn t() {\n    let _ = std::net::UdpSocket::bind;\n}\n",
        ),
    ]
}

/// Other layouts: a test target with a module tree, test targets that share a support module,
/// one that takes it from another crate by `#[path]`, and test files a library declares under
/// `src/`.
const LAYOUTS: &[(&str, &str)] = &[
    (
        "crates/wz-integration-tests/tests/it/main.rs",
        "mod files;\n\n#[path = \"../shared/net.rs\"]\nmod net;\n",
    ),
    (
        "crates/wz-integration-tests/tests/it/files/mod.rs",
        "mod dial;\nmod hears;\nmod quiet;\n",
    ),
    (
        "crates/wz-integration-tests/tests/it/files/dial.rs",
        "use crate::net::bind;\n\npub(crate) fn helper() -> u16 {\n    bind()\n}\n\npub(crate) fn plain() -> u16 {\n    7\n}\n",
    ),
    (
        "crates/wz-integration-tests/tests/it/files/hears.rs",
        "use super::dial::helper;\n\nfn t() {\n    helper();\n}\n",
    ),
    (
        "crates/wz-integration-tests/tests/it/files/quiet.rs",
        "use super::dial::plain;\n\nfn t() {\n    plain();\n}\n",
    ),
    (
        "crates/wz-integration-tests/tests/shared/net.rs",
        "pub fn bind() -> u16 {\n    let _ = std::net::UdpSocket::bind;\n    0\n}\n",
    ),
    (
        "crates/wz-integration-tests/tests/spawned.rs",
        "mod common;\n\nuse common::spawn;\n\nfn t() {\n    spawn();\n}\n",
    ),
    (
        "crates/wz-integration-tests/tests/pathed.rs",
        "mod common;\n\nfn t() {\n    common::spawn();\n}\n",
    ),
    (
        "crates/wz-integration-tests/tests/idle.rs",
        "mod common;\n\nfn t() {\n    common::idle();\n}\n",
    ),
    (
        "crates/wz-integration-tests/tests/common/mod.rs",
        "pub fn spawn() {\n    std::thread::spawn(|| {});\n}\n\npub fn idle() {}\n",
    ),
    (
        "crates/wz-host-interop-tests/tests/zenohd.rs",
        "fn t() {\n    let _ = std::process::Command::new;\n}\n",
    ),
    (
        "crates/wz-session-core/tests/tls.rs",
        "#[path = \"../../wz-tls-mbedtls/tests/common/mod.rs\"]\nmod common;\n\nuse common::{library, End};\n\nfn t() {\n    let _ = library();\n}\n",
    ),
    (
        "crates/wz-tls-mbedtls/tests/common/mod.rs",
        "pub fn library() -> u64 {\n    let _ = std::time::SystemTime::now();\n    0\n}\n\npub struct End;\n",
    ),
    (
        "crates/wz-session-core/src/lib.rs",
        "pub mod engine;\n\n#[cfg(test)]\nmod tests {\n    mod wire;\n}\n",
    ),
    (
        "crates/wz-session-core/src/engine.rs",
        "pub fn run() {}\n\n#[cfg(test)]\nmod tests;\n\n#[cfg(test)]\n#[path = \"engine_frame_tests.rs\"]\nmod frame;\n",
    ),
    (
        "crates/wz-session-core/src/engine/tests.rs",
        "use std::time::Instant;\n\npub(crate) fn stamp() -> u64 {\n    let _ = Instant::now();\n    0\n}\n\nmod sim;\n",
    ),
    (
        "crates/wz-session-core/src/engine/tests/sim.rs",
        "use super::stamp;\n\nfn t() {\n    stamp();\n}\n",
    ),
    (
        "crates/wz-session-core/src/engine_frame_tests.rs",
        "use super::tests::stamp;\n\nfn t() {\n    stamp();\n}\n",
    ),
    (
        "crates/wz-session-core/src/tests/wire.rs",
        "use super::super::engine::tests::stamp;\n\nfn t() {\n    stamp();\n}\n",
    ),
];

fn layout_crates() -> Vec<String> {
    [
        "crates/wz-host-interop-tests",
        "crates/wz-integration-tests",
        "crates/wz-session-core",
        "crates/wz-tls-mbedtls",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

/// The fixture crate's population, as a corpus and the paths of its files.
fn fixture_population() -> (Corpus, Vec<String>) {
    let files: Vec<(String, String)> = fixtures()
        .into_iter()
        .map(|(rel, text)| (format!("{FIXTURE_CRATE}{rel}"), text.to_string()))
        .collect();
    let paths = files.iter().map(|(p, _)| p.clone()).collect();
    (Corpus::in_memory(files), paths)
}

fn sources_of(reach: &BTreeMap<String, Vec<&'static str>>, path: &str) -> Py {
    match reach.get(path) {
        Some(sources) => Py::strs(sources),
        None => Py::None,
    }
}

/// What a module of the fixture crate reaches, by its path below the crate.
fn reach_cases() -> Vec<Case> {
    let (corpus, paths) = fixture_population();
    let tree = Tree::new(&corpus, paths.clone());
    let files = population(&tree, &paths).unwrap_or_default();
    let reach = reach_of(&files, &tree, None, &[]).unwrap_or_default();
    let at = |rel: &str| sources_of(&reach, &format!("{FIXTURE_CRATE}{rel}"));
    vec![
        (
            "a module that names a needle reaches its source",
            at("src/tests/clocked.rs"),
            Py::strs(&["clock"]),
        ),
        (
            "an item imported from the test root brings what it reaches",
            at("src/tests/through.rs"),
            Py::strs(&["clock"]),
        ),
        (
            "an item reaches what the items of its own module it names reach",
            at("src/tests/chained.rs"),
            Py::strs(&["clock"]),
        ),
        (
            "a type brings what its impl blocks reach",
            at("src/tests/typed.rs"),
            Py::strs(&["thread"]),
        ),
        (
            "super::super inside an inline module is the test root",
            at("src/tests/nested.rs"),
            Py::strs(&["clock"]),
        ),
        (
            "a path in code takes the item it names",
            at("src/tests/pathed.rs"),
            Py::strs(&["clock"]),
        ),
        (
            "a glob inside an inline module stays in its file",
            at("src/tests/own.rs"),
            Py::strs::<&str>(&[]),
        ),
        (
            "a needle in a comment or a string is no reach",
            at("src/tests/quoted.rs"),
            Py::strs::<&str>(&[]),
        ),
        (
            "CONTROL: an import from the root is no reach by itself",
            at("src/tests/unit.rs"),
            Py::strs::<&str>(&[]),
        ),
        (
            "an integration target reaches what it names",
            at("tests/integration.rs"),
            Py::strs(&["socket"]),
        ),
        (
            "a socket type a path goes on past is a socket",
            at("tests/qualified.rs"),
            Py::strs(&["socket"]),
        ),
        (
            "a variant that bears a socket type's name is no socket",
            at("src/tests/variant.rs"),
            Py::strs::<&str>(&[]),
        ),
    ]
}

const FIXTURE_ROWS: &[(&str, &str)] = &[
    ("src/tests.rs", "system\tclock,thread\tthe root"),
    (
        "src/tests/clocked.rs",
        "pending\tclock\treads the wall clock",
    ),
    ("src/tests/through.rs", "pending\tclock\tthrough the root"),
    ("src/tests/chained.rs", "pending\tclock\tthrough the root"),
    (
        "src/tests/typed.rs",
        "pending\tthread\tthe stand-in's thread",
    ),
    ("src/tests/nested.rs", "pending\tclock\tthrough the root"),
    ("src/tests/pathed.rs", "pending\tclock\tthrough the root"),
    (
        "tests/integration.rs",
        "system\tsocket\tthe host's sockets are its subject",
    ),
    (
        "tests/qualified.rs",
        "system\tsocket\tthe host's sockets are its subject",
    ),
];

/// The fixture table with each change applied: a row replaced or added, or (None) taken out.
fn fixture_table(change: &[(&str, Option<&str>)], head: &str) -> String {
    let mut merged: Vec<(String, String)> = FIXTURE_ROWS
        .iter()
        .map(|(p, r)| (p.to_string(), r.to_string()))
        .collect();
    for (path, row) in change {
        let at = merged.iter().position(|(p, _)| p == path);
        match (row, at) {
            (None, Some(at)) => {
                merged.remove(at);
            }
            (None, None) => {}
            (Some(row), Some(at)) => merged[at].1 = row.to_string(),
            (Some(row), None) => merged.push((path.to_string(), row.to_string())),
        }
    }
    let mut lines = vec!["# a comment line".to_string(), head.to_string()];
    lines.extend(
        merged
            .iter()
            .map(|(p, r)| format!("{FIXTURE_CRATE}{p}\t{r}")),
    );
    lines.join("\n") + "\n"
}

/// The judgement of the fixture crate against tables.
fn judge_cases() -> Vec<Case> {
    let (corpus, paths) = fixture_population();
    let tree = Tree::new(&corpus, paths.clone());
    let files = population(&tree, &paths).unwrap_or_default();
    let header = HEADER.join("\t");
    let findings = |text: &str| -> Vec<String> {
        match judge(&files, text, &tree, None, &[]) {
            Ok(Ok((found, _))) => found,
            Ok(Err(LostSubject(message))) | Err(message) => vec![message],
        }
    };
    let has = |change: &[(&str, Option<&str>)], fragment: &str| {
        Py::Bool(
            findings(&fixture_table(change, &header))
                .iter()
                .any(|f| f.contains(fragment)),
        )
    };
    let yes = Py::Bool(true);
    let mut cases = vec![
        (
            "the declared tree is green",
            Py::strs(&findings(&fixture_table(&[], &header))),
            Py::strs::<&str>(&[]),
        ),
        (
            "a module that reaches a source with no row is a finding",
            has(
                &[("src/tests/clocked.rs", None)],
                "clocked.rs` reaches clock and has no row",
            ),
            yes.clone(),
        ),
        (
            "a row for a file that is not tracked is a finding",
            has(
                &[("src/tests/gone.rs", Some("pending\tclock\tgone"))],
                "gone.rs` has a row but is not a tracked test module",
            ),
            yes.clone(),
        ),
        (
            "a row with no reason is a finding",
            has(
                &[("src/tests/clocked.rs", Some("pending\tclock\t"))],
                "a row with no reason",
            ),
            yes.clone(),
        ),
        (
            "a stale source is a finding",
            has(
                &[("src/tests/clocked.rs", Some("pending\tclock,socket\tr"))],
                "clocked.rs` no longer reaches socket",
            ),
            yes.clone(),
        ),
        (
            "a row for a module that reaches nothing is a finding",
            has(
                &[("src/tests/quoted.rs", Some("pending\tclock\tr"))],
                "quoted.rs` no longer reaches clock",
            ),
            yes.clone(),
        ),
        (
            "a source the row leaves out is a finding",
            has(
                &[("src/tests/typed.rs", Some("pending\tclock\tr"))],
                "typed.rs` reaches thread, which its row does not declare",
            ),
            yes.clone(),
        ),
        (
            "an unknown kind is a finding",
            has(
                &[("src/tests/clocked.rs", Some("later\tclock\tr"))],
                "kind `later` is not one",
            ),
            yes.clone(),
        ),
        (
            "an unknown source is a finding",
            has(
                &[("src/tests/clocked.rs", Some("pending\twall\tr"))],
                "sources `wall` are not",
            ),
            yes.clone(),
        ),
        (
            "a row of three cells is a finding, not dropped",
            has(
                &[("src/tests/clocked.rs", Some("pending\tclock"))],
                "a row not read as 4",
            ),
            yes.clone(),
        ),
        (
            "a header that is not the table's is a finding",
            Py::Bool(
                findings(&fixture_table(&[], "path\tsources\treason"))
                    .iter()
                    .any(|f| f.contains("the table's header is not")),
            ),
            yes,
        ),
    ];
    let mut lost = Vec::new();
    let empty = Corpus::in_memory(Vec::<(String, String)>::new());
    let none = Tree::new(&empty, Vec::new());
    if matches!(
        judge(
            &Population::new(),
            &fixture_table(&[], &header),
            &none,
            None,
            &[]
        ),
        Ok(Err(_))
    ) {
        lost.push("an empty population");
    }
    if matches!(
        judge(&files, &format!("{header}\n"), &tree, None, &[]),
        Ok(Err(_))
    ) {
        lost.push("a table of no row");
    }
    cases.push((
        "an empty population or table is refused, never a pass",
        Py::strs(&lost),
        Py::strs(&["an empty population", "a table of no row"]),
    ));
    cases
}

/// The system layer by its place: a crate with a module there, one beside it that takes a file of it,
/// and two whose paths only look like it.
fn place_cases() -> Vec<Case> {
    const STAMP: &str = "pub fn stamp() {\n    let _ = std::time::Instant::now();\n}\n";
    const TAKES: &str = "#[path = \"../system/files/clocked.rs\"]\nmod clocked;\n\n\
        fn t() {\n    clocked::stamp();\n}\n";
    let crates = vec!["crates/c".to_string()];
    let placed = "crates/c/tests/system/files/clocked.rs";
    let outside = [
        ("crates/c/src/tests/system/near.rs", STAMP),
        ("crates/c/tests/it/main.rs", TAKES),
        ("crates/c/tests/systems.rs", STAMP),
    ];
    let mut texts = vec![
        ("crates/c/tests/system/main.rs", "mod files;\n"),
        ("crates/c/tests/system/files/mod.rs", "mod clocked;\n"),
        (placed, STAMP),
        ("crates/c/tests/quiet.rs", "fn t() {}\n"),
    ];
    texts.extend(outside);
    let paths: Vec<String> = texts.iter().map(|(path, _)| path.to_string()).collect();
    let corpus = Corpus::in_memory(texts);
    let tree = Tree::new(&corpus, paths.clone());
    let files = population(&tree, &paths).unwrap_or_default();
    let header = HEADER.join("\t");
    let rows: String = outside
        .iter()
        .map(|(path, _)| format!("{path}\tpending\tclock\tr\n"))
        .collect();
    let judged = |rows: &str| match judge(
        &files,
        &format!("{header}\n{rows}"),
        &tree,
        Some(&crates),
        &[],
    ) {
        Ok(Ok((found, counts))) => (found, counts),
        Ok(Err(LostSubject(why))) | Err(why) => (vec![why], Counts::default()),
    };
    let (found, counts) = judged(&rows);
    let named = |found: &[String]| -> Vec<String> {
        found
            .iter()
            .map(|f| f.split('`').nth(1).unwrap_or(f).to_string())
            .collect()
    };
    let census: Vec<String> = match reach_of(&files, &tree, Some(&crates), &[]) {
        Ok(reach) => census_rows(&reach, &header, &crates)
            .iter()
            .map(|row| row.split('\t').next().unwrap_or("").to_string())
            .collect(),
        Err(why) => vec![why],
    };
    let outside: Vec<&str> = outside.iter().map(|(path, _)| *path).collect();
    vec![
        (
            "a module in the place reaches the host with no row",
            Py::strs(&found),
            Py::strs::<&str>(&[]),
        ),
        (
            "the place's modules are counted apart from the unit layer's",
            Py::strs(&[counts.placed, counts.unit].map(|n| n.to_string())),
            Py::strs(&["3", "1"]),
        ),
        (
            "a row for a module in the place is a finding",
            Py::strs(&named(
                &judged(&format!("{rows}{placed}\tsystem\tclock\tr\n")).0,
            )),
            Py::strs(&[placed]),
        ),
        (
            "a module outside the place is owed a row, one that takes the place's file too",
            Py::strs(&named(
                &judged("crates/c/gone.rs\tpending\tclock\tr\n").0[..3],
            )),
            Py::strs(&outside),
        ),
        (
            "the census writes no row for the place",
            Py::strs(&census),
            Py::strs(&outside),
        ),
    ]
}

/// The readers of a use tree, an impl head and a test path.
fn syntax_cases() -> Vec<Case> {
    let paths = |paths: Vec<Vec<String>>| Py::List(paths.iter().map(|p| Py::strs(p)).collect());
    let want_paths: Vec<Vec<String>> = [
        vec!["super", "a"],
        vec!["super", "b", "c"],
        vec!["super", "b", "d"],
        vec!["super"],
    ]
    .iter()
    .map(|p| p.iter().map(|s| s.to_string()).collect())
    .collect();
    let heads = [
        "impl Drop for Router ",
        "impl<F: Fn() -> bool> Foo<F> ",
        "impl<'a> X for &'a Y<'a> ",
    ];
    let tests = [
        "src/tests.rs",
        "src/tests/x.rs",
        "tests/x.rs",
        "src/a_tests.rs",
        "src/engine.rs",
        "benches/b.rs",
    ];
    vec![
        (
            "a use tree expands to its paths",
            paths(expand_use("super::{a, b::{c, d as e}, self}")),
            paths(want_paths),
        ),
        (
            "an impl head names the type it is for",
            Py::List(
                heads
                    .iter()
                    .map(|h| impl_self(h).map_or(Py::None, |n| Py::s(&n)))
                    .collect(),
            ),
            Py::strs(&["Router", "Foo", "Y"]),
        ),
        (
            "a test path is a test module's",
            Py::List(tests.iter().map(|r| Py::Bool(is_test_path(r))).collect()),
            Py::List(
                [true, true, true, true, false, true]
                    .iter()
                    .map(|b| Py::Bool(*b))
                    .collect(),
            ),
        ),
    ]
}

fn placed_at(placed: &BTreeMap<String, Vec<Placement>>, path: &str) -> Py {
    match placed.get(path) {
        Some(places) => Py::List(places.iter().map(Py::placement).collect()),
        None => Py::None,
    }
}

fn place(unit: &str, module: &[&str]) -> Py {
    let module: Vec<String> = module.iter().map(|s| s.to_string()).collect();
    Py::placement(&(unit.to_string(), module))
}

/// The test files of the layouts: every file but a product file.
fn layout_population() -> Vec<String> {
    let crates = layout_crates();
    LAYOUTS
        .iter()
        .map(|(path, _)| path.to_string())
        .filter(|path| is_test_path(below(path, &owner(path, &crates))))
        .collect()
}

/// Where the walk of the targets places a file.
fn placement_cases() -> Vec<Case> {
    let crates = layout_crates();
    let population = layout_population();
    let product: BTreeSet<&str> = LAYOUTS
        .iter()
        .map(|(p, _)| *p)
        .filter(|p| !population.iter().any(|q| q == p))
        .collect();
    let corpus = Corpus::in_memory(LAYOUTS.iter().copied());
    let tree = Tree::whole(&corpus);
    let placed = placements(&tree, &crates, &[]).unwrap_or_default();
    let it = "crates/wz-integration-tests/tests/";
    let session = "crates/wz-session-core/";
    let pathed = Corpus::in_memory([
        ("crates/x/check/entry.rs", "mod util;\n"),
        ("crates/x/check/util.rs", ""),
    ]);
    let pathed_placed = placements(
        &Tree::whole(&pathed),
        &["crates/x".to_string()],
        &["crates/x/check/entry.rs".to_string()],
    )
    .unwrap_or_default();
    let empty = Corpus::in_memory(Vec::<(String, String)>::new());
    let none = Tree::new(&empty, Vec::new());
    let derived: Vec<Py> = [
        "tests/it/files/a.rs",
        "tests/it/main.rs",
        "src/a/tests.rs",
        "benches/b.rs",
        "src/bin/tool/x/mod.rs",
    ]
    .iter()
    .map(|rel| {
        derived_place(&format!("crates/x/{rel}"), "crates/x", &none)
            .map_or(Py::None, |p| Py::placement(&p))
    })
    .collect();
    vec![
        (
            "a product file is not a test module",
            Py::strs(&product.into_iter().collect::<Vec<_>>()),
            Py::strs(&[
                "crates/wz-session-core/src/engine.rs",
                "crates/wz-session-core/src/lib.rs",
            ]),
        ),
        (
            "a `#[path]` is read from the declaring file's directory",
            placed_at(&placed, &format!("{it}shared/net.rs")),
            Py::List(vec![place(&format!("{it}it/main.rs"), &["crate", "net"])]),
        ),
        (
            "a support module two test targets declare has a place in each",
            placed_at(&placed, &format!("{it}common/mod.rs")),
            Py::List(
                ["idle.rs", "pathed.rs", "spawned.rs"]
                    .iter()
                    .map(|name| place(&format!("{it}{name}"), &["crate", "common"]))
                    .collect(),
            ),
        ),
        (
            "a `#[path]` into another crate places the file in the declaring target",
            placed_at(&placed, "crates/wz-tls-mbedtls/tests/common/mod.rs"),
            Py::List(vec![place(
                &format!("{session}tests/tls.rs"),
                &["crate", "common"],
            )]),
        ),
        (
            "a `#[path]` of a file module is its declaration's module",
            placed_at(&placed, &format!("{session}src/engine_frame_tests.rs")),
            Py::List(vec![place(
                &format!("{session}src/lib.rs"),
                &["crate", "engine", "frame"],
            )]),
        ),
        (
            "a declaration inside an inline module adds its name",
            placed_at(&placed, &format!("{session}src/tests/wire.rs")),
            Py::List(vec![place(
                &format!("{session}src/lib.rs"),
                &["crate", "tests", "wire"],
            )]),
        ),
        (
            "a file that is not a root holds its children in the directory of its name",
            placed_at(&placed, &format!("{session}src/engine/tests/sim.rs")),
            Py::List(vec![place(
                &format!("{session}src/lib.rs"),
                &["crate", "engine", "tests", "sim"],
            )]),
        ),
        (
            "a target path a manifest names is a root",
            placed_at(&pathed_placed, "crates/x/check/util.rs"),
            Py::List(vec![place("crates/x/check/entry.rs", &["crate", "util"])]),
        ),
        (
            "a file no walk reaches is placed by its path",
            Py::List(derived),
            Py::List(vec![
                place("crates/x/tests/it/main.rs", &["crate", "files", "a"]),
                place("crates/x/tests/it/main.rs", &["crate"]),
                place("crates/x/src/lib.rs", &["crate", "a", "tests"]),
                place("crates/x/benches/b.rs", &["crate"]),
                place("crates/x/src/bin/tool/main.rs", &["crate", "x"]),
            ]),
        ),
    ]
}

/// What the layouts' test modules reach.
fn far() -> BTreeMap<String, Vec<&'static str>> {
    let corpus = Corpus::in_memory(LAYOUTS.iter().copied());
    let tree = Tree::whole(&corpus);
    let files = population(&tree, &layout_population()).unwrap_or_default();
    reach_of(&files, &tree, Some(&layout_crates()), &[]).unwrap_or_default()
}

/// What a module reaches through the module tree of its target.
fn layout_reach_cases() -> Vec<Case> {
    let far = far();
    let it = "crates/wz-integration-tests/tests/";
    let session = "crates/wz-session-core/";
    let at = |path: String| sources_of(&far, &path);
    let none = || Py::strs::<&str>(&[]);
    vec![
        (
            "a module of a test target takes a `crate::` item a `#[path]` module holds",
            at(format!("{it}it/files/dial.rs")),
            Py::strs(&["socket"]),
        ),
        (
            "a `super::` of a file under a test target's tree is its parent there",
            at(format!("{it}it/files/hears.rs")),
            Py::strs(&["socket"]),
        ),
        (
            "CONTROL: an item of the same tree that reaches nothing brings nothing",
            at(format!("{it}it/files/quiet.rs")),
            none(),
        ),
        (
            "CONTROL: a root that declares a module that reaches a source is no reach by itself",
            at(format!("{it}it/main.rs")),
            none(),
        ),
        (
            "a `use` of a file module the target root declares takes its item",
            at(format!("{it}spawned.rs")),
            Py::strs(&["thread"]),
        ),
        (
            "a path in code that starts at a declared file module takes its item",
            at(format!("{it}pathed.rs")),
            Py::strs(&["thread"]),
        ),
        (
            "CONTROL: a declared file module's item that reaches nothing brings nothing",
            at(format!("{it}idle.rs")),
            none(),
        ),
        (
            "an item of another crate's support module brings what it reaches",
            at(format!("{session}tests/tls.rs")),
            Py::strs(&["clock"]),
        ),
        (
            "`super::` from a `#[path]` file is the module that declares it",
            at(format!("{session}src/engine_frame_tests.rs")),
            Py::strs(&["clock"]),
        ),
        (
            "`super::super` from a file an inline module declares climbs past it",
            at(format!("{session}src/tests/wire.rs")),
            Py::strs(&["clock"]),
        ),
        (
            "a child of a `tests.rs` takes from it by `super::`",
            at(format!("{session}src/engine/tests/sim.rs")),
            Py::strs(&["clock"]),
        ),
    ]
}

/// The census rows of the layouts.
fn census_cases() -> Vec<Case> {
    let it = "crates/wz-integration-tests/tests/";
    let session = "crates/wz-session-core/";
    let header = HEADER.join("\t");
    let census = census_rows(
        &far(),
        &format!("{header}\n{it}common/mod.rs\tsystem\tthread\tr\n"),
        &layout_crates(),
    );
    let first = |line: &String| line.split('\t').next().unwrap_or("").to_string();
    let wanted = [
        "crates/wz-host-interop-tests/tests/zenohd.rs".to_string(),
        format!("{it}spawned.rs"),
        format!("{session}src/engine/tests.rs"),
    ];
    let quiet = [
        format!("{it}common/mod.rs"),
        format!("{it}it/files/quiet.rs"),
    ];
    vec![
        (
            "the census gives an interoperation suite kind system and another crate pending",
            Py::strs(
                &census
                    .iter()
                    .filter(|l| wanted.contains(&first(l)))
                    .collect::<Vec<_>>(),
            ),
            Py::strs(&[
                format!("crates/wz-host-interop-tests/tests/zenohd.rs\tsystem\tprocess\t{CENSUS_REASON}"),
                format!("{it}spawned.rs\tsystem\tthread\t{CENSUS_REASON}"),
                format!("{session}src/engine/tests.rs\tpending\tclock\t{CENSUS_REASON}"),
            ]),
        ),
        (
            "CONTROL: a module with a row, or that reaches nothing, takes no census row",
            Py::strs(
                &census
                    .iter()
                    .filter(|l| quiet.contains(&first(l)))
                    .collect::<Vec<_>>(),
            ),
            Py::strs::<&str>(&[]),
        ),
    ]
}

/// The ratchet of the wall clock's lines: what a lib test module counts, and each finding of the
/// table against the counts.
fn clock_cases() -> Vec<Case> {
    let lib = "crates/wz-capi-coop/src/tests/clocked.rs";
    let quiet = "crates/wz-capi-coop/src/tests/quiet.rs";
    let inline = "crates/wz-capi-coop/src/engine.rs::tests";
    let files: Population = [
        (
            lib,
            "fn t() {\n    Instant::now();\n    thread::sleep(d); Instant::now();\n}\n",
        ),
        (
            quiet,
            "fn q() {\n    let at = Instant;\n    nap::sleep(d);\n}\n",
        ),
        (inline, "mod tests {\n    fn i() { thread::sleep(d); }\n}\n"),
        (
            "crates/wz-capi-coop/tests/outside.rs",
            "fn o() { let at = Instant::now(); }\n",
        ),
        (HARNESS[0], "fn h() { let at = Instant::now(); }\n"),
    ]
    .into_iter()
    .map(|(path, text)| (path.to_string(), text))
    .collect();
    let crates = ["crates/wz-capi-coop".to_string()];
    let lines = clock_lines(&files, &crates);
    let modules: BTreeSet<&str> = [lib, quiet, inline].into_iter().collect();
    let header = CLOCK_HEADER.join("\t");
    let held = format!("{header}\n{lib}\t2\n{inline}\t1\n");
    let findings =
        |rows: &str| judge_clock(&lines, &modules, &format!("# a comment\n{header}\n{rows}"));
    let has =
        |rows: &str, fragment: &str| Py::Bool(findings(rows).iter().any(|f| f.contains(fragment)));
    let yes = Py::Bool(true);
    vec![
        (
            "a lib test module counts each line that reads the wall clock or sleeps once; an \
             integration test and the harness count nothing",
            Py::strs(
                &lines
                    .iter()
                    .map(|(path, n)| format!("{path} {n}"))
                    .collect::<Vec<_>>(),
            ),
            Py::strs(&[format!("{inline} 1"), format!("{lib} 2")]),
        ),
        (
            "the ratchet that holds every count is green",
            Py::strs(&judge_clock(&lines, &modules, &held)),
            Py::strs::<&str>(&[]),
        ),
        (
            "a module whose lines grew past its row is a finding",
            has(
                &format!("{lib}\t1\n{inline}\t1\n"),
                "on 2 line(s), past its row's 1",
            ),
            yes.clone(),
        ),
        (
            "a module with lines and no row is a finding",
            has(
                &format!("{lib}\t2\n"),
                "on 1 line(s) and has no ratchet row",
            ),
            yes.clone(),
        ),
        (
            "a row above its module's lines is a finding that names the lower row",
            has(&format!("{lib}\t3\n{inline}\t1\n"), "lower the row to 2"),
            yes.clone(),
        ),
        (
            "a row for a module that reads nothing of the clock any more is a finding",
            has(
                &format!("{lib}\t2\n{inline}\t1\n{quiet}\t1\n"),
                "take its ratchet row out",
            ),
            yes.clone(),
        ),
        (
            "a row of zero is a finding",
            has(
                &format!("{lib}\t2\n{inline}\t1\n{quiet}\t0\n"),
                "a ratchet row of 0 lines",
            ),
            yes.clone(),
        ),
        (
            "a row for the harness is a finding",
            has(
                &format!("{lib}\t2\n{inline}\t1\n{}\t1\n", HARNESS[0]),
                "is the tests' harness",
            ),
            yes.clone(),
        ),
        (
            "a row for a module that is no lib test module is a finding",
            has(
                &format!("{lib}\t2\n{inline}\t1\ncrates/wz-capi-coop/tests/outside.rs\t1\n"),
                "is not a lib test module",
            ),
            yes.clone(),
        ),
        (
            "two rows of one module are a finding",
            has(
                &format!("{lib}\t2\n{lib}\t2\n{inline}\t1\n"),
                "has 2 ratchet rows",
            ),
            yes.clone(),
        ),
        (
            "a row whose count is no number is a finding",
            has(
                &format!("{lib}\ttwo\n{inline}\t1\n"),
                "a ratchet row not read as",
            ),
            yes.clone(),
        ),
        (
            "a header that is not the ratchet's is a finding",
            Py::Bool(
                judge_clock(
                    &lines,
                    &modules,
                    &format!("path\tcount\n{lib}\t2\n{inline}\t1\n"),
                )
                .iter()
                .any(|f| f.contains("the ratchet's header is not")),
            ),
            yes,
        ),
    ]
}

/// The readers of the manifests.
fn manifest_cases() -> Vec<Case> {
    let crates = ["crates/a".to_string(), "crates/a/sub".to_string()];
    vec![
        (
            "the covered crates are the manifests below crates/ that declare a package",
            Py::strs(&covered_crates([
                ("crates/Cargo.toml", "[package]\n"),
                ("crates/a/Cargo.toml", "[package]\n"),
                ("crates/a/sub/Cargo.toml", "[package]\nname = \"sub\"\n"),
                ("crates/v/Cargo.toml", "[workspace]\nmembers = []\n"),
            ])),
            Py::strs(&["crates/a", "crates/a/sub"]),
        ),
        (
            "a file belongs to the deepest crate that holds it",
            Py::strs(
                &[
                    "crates/a/sub/tests/x.rs",
                    "crates/a/tests/x.rs",
                    "crates/b/tests/x.rs",
                ]
                .iter()
                .map(|p| owner(p, &crates))
                .collect::<Vec<_>>(),
            ),
            Py::strs(&["crates/a/sub", "crates/a", "crates/b"]),
        ),
        (
            "a manifest's target paths are its target tables' alone",
            Py::strs(&target_paths(
                "[package]\nname = \"x\"\n\n[dependencies.y]\npath = \"../y\"\n\n[[test]]\nname = \"it\"\npath = \"tests/it/main.rs\"\n",
            )),
            Py::strs(&["tests/it/main.rs"]),
        ),
    ]
}

/// What each source's needles take in, and what they leave out, read from one text each.
fn needle_cases() -> Vec<Case> {
    let of = |text: &str| Py::strs(&source_names(direct(text)));
    vec![
        (
            "a socket type's constructor is a socket",
            of("fn t() {\n    let _ = TcpStream::connect(\"a\");\n}\n"),
            Py::strs(&["socket"]),
        ),
        (
            "a socket type a path goes on past is a socket",
            of("fn t() {\n    let _ = std::os::unix::net::UnixStream::pair();\n}\n"),
            Py::strs(&["socket"]),
        ),
        (
            "a socket type named in a signature is a socket",
            of("fn t(link: &TcpListener) {}\n"),
            Py::strs(&["socket"]),
        ),
        (
            "a socket type in a use list is a socket",
            of("use std::net::{TcpListener, UdpSocket};\n"),
            Py::strs(&["socket"]),
        ),
        (
            "a socket type at the end of a module's path is a socket",
            of("fn t(host: &Host<host::UdpSocket>) {}\n"),
            Py::strs(&["socket"]),
        ),
        (
            "a socket type imported under another name is a socket",
            of("use std::net::UdpSocket as PeerSocket;\n"),
            Py::strs(&["socket"]),
        ),
        (
            "CONTROL: a variant that bears a socket type's name is no socket",
            of("fn t() {\n    let _ = frame_unit(Framing::TcpStream, &[]);\n}\n"),
            Py::strs::<&str>(&[]),
        ),
        (
            "the guard of the host's tests waits on the wall clock for the module that takes it",
            of("use wz_host_test_support::stall::until;\n"),
            Py::strs(&["clock"]),
        ),
        (
            "a write of the process's environment is state every test of the process shares",
            of("fn t() {\n    std::env::set_var(\"K\", \"v\");\n}\n"),
            Py::strs(&["global"]),
        ),
        (
            "a removal from the process's environment is shared state too",
            of("fn t() {\n    std::env::remove_var(\"K\");\n}\n"),
            Py::strs(&["global"]),
        ),
        (
            "a move of the process's working directory is shared state",
            of("fn t(dir: &Path) {\n    std::env::set_current_dir(dir).unwrap();\n}\n"),
            Py::strs(&["global"]),
        ),
        (
            "a mutable static is shared state",
            of("static mut SEEN: u32 = 0;\n"),
            Py::strs(&["global"]),
        ),
        (
            "CONTROL: a reference that lives as long as the program is a lifetime, no static",
            of("fn t() {\n    let kept: &'static mut [u8] = vec![0u8; 4].leak();\n}\n"),
            Py::strs::<&str>(&[]),
        ),
        (
            "CONTROL: a read of the environment shares nothing",
            of("fn t() {\n    let _ = std::env::var(\"K\");\n}\n"),
            Py::strs::<&str>(&[]),
        ),
        (
            "CONTROL: the environment a child is given is the child's own",
            of("fn t() {\n    let _ = std::process::Command::new(\"p\").env(\"K\", \"v\");\n}\n"),
            Py::strs(&["process"]),
        ),
        (
            "CONTROL: a static that is not mutable is no reach",
            of("static SEEN: u32 = 0;\n"),
            Py::strs::<&str>(&[]),
        ),
        (
            "the runtime's blocking pool is a thread of the test's own",
            of("async fn t() {\n    tokio::task::spawn_blocking(|| {}).await.unwrap();\n}\n"),
            Py::strs(&["thread"]),
        ),
        (
            "a runtime of several workers runs the test on threads of its own",
            of("fn t() {\n    let _ = tokio::runtime::Builder::new_multi_thread();\n}\n"),
            Py::strs(&["thread"]),
        ),
        (
            "a test that asks its runtime for workers runs on threads of its own",
            of("#[tokio::test(flavor = \"multi_thread\", worker_threads = 2)]\nasync fn t() {}\n"),
            Py::strs(&["thread"]),
        ),
        (
            "CONTROL: a runtime of the test's thread alone is no thread of its own",
            of("fn t() {\n    let _ = tokio::runtime::Builder::new_current_thread();\n}\n"),
            Py::strs::<&str>(&[]),
        ),
        (
            "a socket of the host's own domain is a host socket",
            of("fn t() {\n    let _ = std::os::unix::net::UnixStream::pair();\n}\n"),
            Py::strs(&["socket"]),
        ),
        (
            "a listener and a datagram end of the host's own domain are host sockets",
            of("use std::os::unix::net::{UnixDatagram, UnixListener};\n"),
            Py::strs(&["socket"]),
        ),
        (
            "a socket made through socket2 is a host socket",
            of("fn t() {\n    let _ = socket2::Socket::new;\n}\n"),
            Py::strs(&["socket"]),
        ),
        (
            "a port the shared picker hands is one it found by binding a host socket",
            of("fn t() {\n    let port = wz_host_test_support::free_port();\n}\n"),
            Py::strs(&["socket"]),
        ),
        (
            "a port held refusing is a host socket held open",
            of("use wz_host_test_support::refusing_port;\n"),
            Py::strs(&["socket"]),
        ),
        (
            "a listener bound off the host's own choice of port is a host socket",
            of("fn t() {\n    let (listener, port) = bind_unautoselected();\n}\n"),
            Py::strs(&["socket"]),
        ),
        (
            "CONTROL: a port a test names in a locator of the simulated world binds nothing",
            of("fn t() {\n    let locator = Streams::at(7447);\n}\n"),
            Py::strs::<&str>(&[]),
        ),
    ]
}

/// The async runtime's clock, read by whether each test pauses it.
fn runtime_clock_cases() -> Vec<Case> {
    let of = |text: &str| Py::strs(&source_names(of_module(text)));
    let none = || Py::strs::<&str>(&[]);
    const PAUSED_TEST: &str = "#[tokio::test(start_paused = true)]\nasync fn t() {\n    \
        let at = tokio::time::Instant::now();\n    tokio::time::sleep(D).await;\n    \
        assert_eq!(at.elapsed(), D);\n}\n";
    const HELPER: &str = "async fn until() {\n    tokio::time::sleep(D).await;\n}\n\
        async fn both() {\n    until().await;\n}\n";
    const CALLER: &str = "async fn t() {\n    both().await;\n}\n";
    vec![
        (
            "a paused runtime's clock is no wall clock",
            of(PAUSED_TEST),
            none(),
        ),
        (
            "the same test without its pause reaches the clock",
            of(&PAUSED_TEST.replace("(start_paused = true)", "")),
            Py::strs(&["clock"]),
        ),
        (
            "a pause said to be off is none",
            of(&PAUSED_TEST.replace("true", "false")),
            Py::strs(&["clock"]),
        ),
        (
            "a test that pauses the clock itself is paused",
            of(&PAUSED_TEST.replace("(start_paused = true)", "").replace("let at", "tokio::time::pause();\n    let at")),
            none(),
        ),
        (
            "and one that lets it go again is not",
            of(&PAUSED_TEST.replace("let at", "tokio::time::resume();\n    let at")),
            Py::strs(&["clock"]),
        ),
        (
            "a sleep alone of a running clock reaches it",
            of("#[tokio::test]\nasync fn t() {\n    tokio::time::sleep(D).await;\n}\n"),
            Py::strs(&["clock"]),
        ),
        (
            "a paused test beside one that is not hides nothing",
            of(&format!("{PAUSED_TEST}#[tokio::test]\nasync fn u() {{\n    tokio::time::sleep(D).await;\n}}\n")),
            Py::strs(&["clock"]),
        ),
        (
            "a running test waits through the module's helpers",
            of(&format!("{HELPER}#[tokio::test]\n{CALLER}")),
            Py::strs(&["clock"]),
        ),
        (
            "CONTROL: a paused one through the same helpers does not",
            of(&format!("{HELPER}#[tokio::test(start_paused = true)]\n{CALLER}")),
            none(),
        ),
        (
            "a name a `use` binds is the runtime's",
            of("use tokio::time::{sleep, Duration};\n#[tokio::test]\nasync fn t() {\n    sleep(D).await;\n}\n"),
            Py::strs(&["clock"]),
        ),
        (
            "and its clock is paused with the test",
            of("use tokio::time::Instant;\n#[tokio::test(start_paused = true)]\nasync fn t() {\n    Instant::now();\n}\n"),
            none(),
        ),
        (
            "the host's clock in a paused test is the host's",
            of("use std::time::Instant;\n#[tokio::test(start_paused = true)]\nasync fn t() {\n    \
                tokio::time::sleep(D).await;\n    Instant::now();\n}\n"),
            Py::strs(&["clock"]),
        ),
        (
            "CONTROL: a test that never waits reads no clock of a module that does",
            of(&format!("{HELPER}#[tokio::test]\nasync fn t() {{\n    assert!(true);\n}}\n")),
            none(),
        ),
    ]
}

/// Every expectation of the selftest, in its order.
fn cases() -> Vec<Case> {
    let mut all = reach_cases();
    all.extend(judge_cases());
    all.extend(place_cases());
    all.extend(syntax_cases());
    all.extend(placement_cases());
    all.extend(layout_reach_cases());
    all.extend(census_cases());
    all.extend(clock_cases());
    all.extend(manifest_cases());
    all.extend(inline_cases());
    all.extend(needle_cases());
    all.extend(runtime_clock_cases());
    all
}

/// A product file of a covered crate: inline modules a test `cfg` makes test modules, one under
/// `not(test)`, one with no `cfg`, one in a comment and one nested in a module that is not.
const INLINE_PRODUCT: &str = r#"use std::time::Instant;

pub fn stamp() -> u64 {
    let _ = Instant::now();
    0
}

mod imp {
    fn f() {
        std::thread::spawn(|| {});
    }
}

// #[cfg(test)] mod quoted { fn q() { std::thread::spawn(|| {}); } }

#[cfg(test)]
mod tests {
    use super::stamp;

    #[test]
    fn t() {
        let _ = stamp();
        let s = "mod fake {";
        std::thread::scope(|_| {});
    }

    mod nested {
        fn n() {
            let _ = std::process::Command::new;
        }
    }
}

#[cfg(not(test))]
mod live {
    fn l() {
        std::thread::sleep(D);
    }
}

#[cfg(all(test, feature = "x"))]
pub(crate) mod gated_tests {
    fn g() {
        let _ = std::net::UdpSocket::bind;
    }
}

#[cfg(test)]
#[cfg(any(miri, clippy))]
mod interpreted {
    fn i() {
        std::thread::spawn(|| {});
    }
}

#[cfg(all(test, not(miri)))]
mod not_interpreted {
    fn n() {}
}

mod outer {
    #[cfg(test)]
    mod tests {
        fn o() {}
    }
}
"#;

/// The inline test modules of product files, what they reach and how the table judges them.
fn inline_cases() -> Vec<Case> {
    let held = "crates/wz-session-core/src/held.rs";
    let corpus = Corpus::in_memory([
        (held, INLINE_PRODUCT),
        (
            "crates/wz-session-core/src/held_tests.rs",
            "#[cfg(test)]\nmod t {\n}\n",
        ),
        ("crates/wz-other/src/held.rs", INLINE_PRODUCT),
    ]);
    let tree = Tree::whole(&corpus);
    let crates = [
        "crates/wz-other".to_string(),
        "crates/wz-session-core".to_string(),
    ];
    let inline = inline_files(&tree, &crates).unwrap_or_default();
    let module = |chain: &str| format!("{held}{INLINE_SEP}{chain}");
    let other = |chain: &str| format!("crates/wz-other/src/held.rs{INLINE_SEP}{chain}");
    let tests_text = inline.get(&module("tests")).copied().unwrap_or("");
    let reach = reach_of(&inline, &tree, Some(&crates[..]), &[]).unwrap_or_default();
    let header = HEADER.join("\t");
    let table = format!(
        "{header}\n{}\tsystem\tthread,process\tits threads are its subject\n{}\tpending\tsocket\t\
         binds a socket\n{}\tsystem\tthread,process\tthe same\n{}\tpending\tsocket\tthe same\n",
        module("tests"),
        module("gated_tests"),
        other("tests"),
        other("gated_tests")
    );
    let findings = |text: &str| -> Vec<String> {
        match judge(&inline, text, &tree, None, &[]) {
            Ok(Ok((found, _))) => found,
            Ok(Err(LostSubject(message))) | Err(message) => vec![message],
        }
    };
    let chains: Vec<Py> = tree
        .blanked(held)
        .map(inline_test_modules)
        .unwrap_or_default()
        .iter()
        .map(|(chain, _, _)| Py::module(chain))
        .collect();
    let lost_row = format!("{}` reaches socket and has no row", module("gated_tests"));
    vec![
        (
            "each outermost inline test module of a product file of any covered crate is a module, \
             and one the interpreter alone runs is none",
            Py::strs(&inline.keys().collect::<Vec<_>>()),
            Py::strs(&[
                other("gated_tests"),
                other("not_interpreted"),
                other("outer::tests"),
                other("tests"),
                module("gated_tests"),
                module("not_interpreted"),
                module("outer::tests"),
                module("tests"),
            ]),
        ),
        (
            "CONTROL: a test file of a crate holds no inline test module of its own",
            Py::Bool(
                inline
                    .keys()
                    .any(|path| path.starts_with("crates/wz-session-core/src/held_tests.rs")),
            ),
            Py::Bool(false),
        ),
        (
            "an inline test module of another crate reaches what it names",
            sources_of(&reach, &other("tests")),
            Py::strs(&["thread", "process"]),
        ),
        (
            "an inline test module's text starts at its attributes and blanks its literals",
            Py::Tuple(vec![
                Py::Bool(tests_text.starts_with("#[cfg(test)]\nmod tests {")),
                Py::Bool(!tests_text.contains("mod fake")),
            ]),
            Py::Tuple(vec![Py::Bool(true), Py::Bool(true)]),
        ),
        (
            "an inline test module reaches what it and the modules inside it name, and no product \
             item's needle",
            sources_of(&reach, &module("tests")),
            Py::strs(&["thread", "process"]),
        ),
        (
            "a test cfg among others, before a visibility, makes an inline test module",
            sources_of(&reach, &module("gated_tests")),
            Py::strs(&["socket"]),
        ),
        (
            "CONTROL: an inline test module that names no needle reaches nothing",
            sources_of(&reach, &module("outer::tests")),
            Py::strs::<&str>(&[]),
        ),
        (
            "CONTROL: not(test), no cfg, a comment or the interpreter's cfg makes no inline test \
             module",
            Py::List(chains),
            Py::List(vec![
                Py::module(&["tests".to_string()]),
                Py::module(&["gated_tests".to_string()]),
                Py::module(&["not_interpreted".to_string()]),
                Py::module(&["outer".to_string(), "tests".to_string()]),
            ]),
        ),
        (
            "an inline test module is judged against its row",
            Py::strs(&findings(&table)),
            Py::strs::<&str>(&[]),
        ),
        (
            "an inline test module that reaches a source with no row is a finding",
            Py::Bool(
                findings(&table.replace("gated_tests\t", "gone\t"))
                    .iter()
                    .any(|f| f.contains(&lost_row)),
            ),
            Py::Bool(true),
        ),
        (
            "a scoped thread is a thread of the test's own",
            Py::strs(&source_names(direct(
                "std::thread::scope(|s| { s.spawn(|| {}); });",
            ))),
            Py::strs(&["thread"]),
        ),
    ]
}

fn selftest() -> Report {
    let mut report = Report::default();
    let mut failures = Vec::new();
    for (name, got, want) in cases() {
        if got == want {
            report.out(format!("  selftest -- {name}: ok"));
        } else {
            report.out(format!(
                "  selftest -- {name}: FAIL got {} want {}",
                got.repr(),
                want.repr()
            ));
            failures.push(name);
        }
    }
    if failures.is_empty() {
        report.out("deterministic-test-layer selftest: OK");
    } else {
        report.out(format!(
            "deterministic-test-layer selftest: FAILED: {}",
            failures.join(", ")
        ));
        report.code = 1;
    }
    report
}

const CLI: Cli = Cli::new(&[
    Arg::flag(&["--check"], "check"),
    Arg::flag(&["--selftest"], "selftest"),
    Arg::flag(&["--rows"], "rows")
        .help("print a row for each module that reaches a source and has none"),
])
.description(
    "R4730 (no register item) -- a unit test module reaches no wall clock, no host socket, no",
)
.groups(&[Group {
    dests: &["check", "selftest", "rows"],
    required: true,
}]);

/// The gate.
pub struct DeterministicTestLayer;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &DeterministicTestLayer;

impl Gate for DeterministicTestLayer {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify deterministic_test_layer_gate")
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
            Ok(corpus) => check(corpus),
            Err(e) => failed(e),
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let prog = prog(self);
        let args = match CLI.parse(prog, argv) {
            Ok(args) => args,
            Err(stop) => return stop.into(),
        };
        if args.flag("selftest") {
            return self.selftest(cx);
        }
        if args.flag("rows") {
            return match cx.corpus() {
                Ok(corpus) => print_census(corpus),
                Err(e) => failed(e),
            };
        }
        self.check(cx)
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
        assert_eq!(super::GATE.name(), "deterministic_test_layer_gate");
    }

    fn holds(cases: Vec<Case>) {
        for (name, got, want) in cases {
            assert_eq!(got, want, "{name}: got {} want {}", got.repr(), want.repr());
        }
    }

    #[test]
    fn deterministic_test_layer_reads_what_a_module_reaches() {
        holds(reach_cases());
    }

    #[test]
    fn deterministic_test_layer_reads_inline_test_modules_of_product_files() {
        holds(inline_cases());
    }

    #[test]
    fn deterministic_test_layer_reads_each_sources_needles() {
        holds(needle_cases());
    }

    #[test]
    fn deterministic_test_layer_judges_the_table() {
        holds(judge_cases());
    }

    #[test]
    fn deterministic_test_layer_reads_use_trees_impl_heads_and_test_paths() {
        holds(syntax_cases());
    }

    #[test]
    fn deterministic_test_layer_places_a_file_by_its_target() {
        holds(placement_cases());
    }

    #[test]
    fn deterministic_test_layer_reads_reach_through_the_module_tree() {
        holds(layout_reach_cases());
    }

    #[test]
    fn deterministic_test_layer_writes_census_rows() {
        holds(census_cases());
    }

    #[test]
    fn deterministic_test_layer_holds_the_ratchet_of_the_wall_clock() {
        holds(clock_cases());
    }

    #[test]
    fn deterministic_test_layer_reads_the_manifests() {
        holds(manifest_cases());
    }

    #[test]
    fn deterministic_test_layer_selftest_passes_and_says_so() {
        let report = selftest();
        assert_eq!(report.code, 0, "{}", report.stdout);
        assert!(report
            .stdout
            .ends_with("deterministic-test-layer selftest: OK\n"));
        assert_eq!(report.stdout.lines().count(), cases().len() + 1);
    }

    #[test]
    fn deterministic_test_layer_reads_identifiers_as_the_pattern_does() {
        let pattern = Re::new(
            r"(?<![A-Za-z0-9_:])(?<![^.]\.)([A-Za-z_][A-Za-z0-9_]*)",
            pyre::NONE,
        );
        for text in [
            "a.b c::d ..e f_1 2g x.y.z é_h .i",
            "foo(bar).baz ::q r..s",
            ".a b",
        ] {
            let by_hand: BTreeSet<&str> = referred(text).into_iter().collect();
            let found = pattern.findall(text);
            let by_pattern: BTreeSet<&str> = found.iter().map(String::as_str).collect();
            assert_eq!(by_hand, by_pattern, "{text}");
        }
    }

    #[test]
    fn deterministic_test_layer_mirrors_its_argparse() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let none = GATE.main(&cx, &[]);
        assert_eq!(none.code, 2);
        assert_eq!(
            none.stderr,
            "usage: wz-verify deterministic_test_layer_gate [-h]\n                                               \
             (--check | --selftest | --rows)\n\
             wz-verify deterministic_test_layer_gate: error: one of the arguments --check --selftest --rows is required\n"
        );
        let both = GATE.main(&cx, &["--check".to_string(), "--rows".to_string()]);
        assert!(both
            .stderr
            .ends_with("error: argument --rows: not allowed with argument --check\n"));
        let help = GATE.main(&cx, &["-h".to_string()]);
        assert_eq!(help.code, 0);
        assert!(help.stdout.contains(
            "  --rows      print a row for each module that reaches a source and has none\n"
        ));
        assert!(help.stdout.contains("\nR4730 (no register item) -- a unit test module reaches no wall clock, no host\nsocket, no\n"));
    }
}
