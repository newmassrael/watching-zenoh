// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `deterministic-test-layer`: a unit test module reaches no wall clock, no host socket, no
//! thread of its own, no host randomness and no process; a test whose subject is the host lives in
//! its crate's place of the system layer.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! deterministic_test_layer_gate`.
//!
//! # The rule
//!
//! A unit test module reaches no wall clock, no host socket, no thread of its own, no host
//! randomness, no process and no state the tests of its process share
//! (`docs/deterministic-tests.md`, sections 4 and 5). The population is every test file of a crate
//! with a tracked manifest under `crates/`, read with comments and literal bodies blanked and placed
//! in the cargo target it is compiled into.
//!
//! Which modules still do is no table's: the code says it. Named the commit a change lands on
//! (`--base`), the gate reads two trees with one reader, this one and the one it stands on
//! ([`base_tree`]), and refuses a module that reaches a source here and did not there ([`judge`]),
//! so those that are left only fall. Named none, it reads this tree and says how many are left.
//!
//! A crate's `tests/system/` is the system layer by its place
//! (`docs/design/system-test-place.md`): a module there may reach the host. What it
//! may do there is `host_test_rule_gate`'s. A module outside it that takes a file of it by a
//! `#[path]` reaches what the file reaches, and is refused as any other.
//!
//! A bench, by its `benches/` directory, may read the clock and start threads: it measures what
//! something takes, and what threads cost each other. One that starts threads judges nothing: no
//! assertion, no panic of its own, no exit. This reads the bench's own text for it, and not what a
//! helper it calls asserts.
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
//! not read; the `worker_threads =` beside it, or the builder's `new_multi_thread`, is. A field
//! of that name starts no worker, and an instant built from the epoch reads no clock.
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
//! A file is read from the disk where the index names it, so a new one is read once it is added; its
//! comments and literal bodies are blanked by the language's lexer (`wz_corpus::strip`), and bytes
//! that are not UTF-8 are replaced.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::{Arc, LazyLock, OnceLock};

use wz_corpus::argparse::{Arg, Cli, Group};
use wz_corpus::jobs::par_map;
use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus, Literals, ObjectId, SourceFile};

use crate::base_tree;
use crate::counts::Parts;
use crate::gate::{prog, Context, Gate, Origin, Reads, Report};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &["the location of the tree", "the tree this one stands on"],
};

/// What a run of the selftest alone reads (`Gate::selftest_reads`), as its run over this
/// repository traces it.
pub const SELFTEST_READS: Reads = Reads {
    graph: false,
    paths: &[],
    env: &[],
    outside: &[],
};

/// Where a crate keeps its tests of the host, below its directory
/// (`docs/design/system-test-place.md`): a module there is of the system layer by its path.
const PLACE: &str = "tests/system/";

/// What a unit test module may not reach, by source, in the order of the script's table; each
/// needle is read in text with comments and literal bodies blanked.
const SOURCES: &[(&str, &[&str])] = &[
    (
        "clock",
        &[
            r"\bInstant::now\b",
            r"\bSystemTime::now\b",
            r"\bUNIX_EPOCH.elapsed\b",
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
            r"\bworker_threads = ",
        ],
    ),
    (
        "random",
        &[
            r"\bPosixEntropy\b",
            // What draws from the host, not the crate: a generator made from a seed the test
            // names (`StdRng::seed_from_u64`) draws the same in every run.
            r"\bthread_rng\b",
            r"\brand::random\b",
            r"\bStdRng::from_entropy\b",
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
        let holds = path
            .strip_prefix(krate.as_str())
            .is_some_and(|rest| rest.starts_with('/'));
        if holds && krate.len() > best.len() {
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

/// What ends a test as failed by a word of its own. A step that cannot go on (`expect`) is none.
static VERDICTS: LazyLock<Re> = LazyLock::new(|| {
    re(
        r"\b(?:(?:debug_|prop_)?assert(?:_eq|_ne|_matches)?|panic|unreachable|todo|unimplemented)!|\bprocess::exit\b",
        pyre::NONE,
    )
});

/// What a bench that starts threads and judges is said to reach.
const JUDGED_THREADS: &str = "threads beside a verdict of its own";

/// What a bench reaches of `sources`, `text` its own with comments and literal bodies blanked. The
/// clock is what it measures, and so is what threads cost each other, where it judges nothing: what
/// they come to depends on how the host schedules them, and a bench that only prints cannot fail by
/// it. On one thread it may hold that it measured what it names, which every run of it does alike.
fn of_bench(sources: &[&'static str], text: &str) -> Vec<&'static str> {
    sources
        .iter()
        .filter_map(|source| match *source {
            "clock" => None,
            "thread" => VERDICTS.is_match(text).then_some(JUDGED_THREADS),
            other => Some(other),
        })
        .collect()
}

/// Whether a module is a bench's, by a `benches` directory above it: the crate's, or one among its
/// unit tests for what only a private item shows. What it may reach is [`of_bench`]'s, and that it
/// judges no time, sleeps nowhere and bounds no wait `host_test_rule_gate` holds.
pub fn in_bench(path: &str, crates: &[String]) -> bool {
    let krate = owner(path, crates);
    let (dirs, _) = below(path, &krate).rsplit_once('/').unwrap_or_default();
    dirs.split('/').any(|dir| dir == "benches")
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
    text: &str,
    kept: impl FnOnce() -> Result<&'a str, String>,
) -> Result<Vec<Decl>, String> {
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

/// What was read of the files, the modules and the targets of a tree, kept for the tree read after
/// it: what the two hold alike is read once.
#[derive(Default)]
pub(crate) struct Held<'c> {
    files: Kept<File<'c>>,
    modules: Kept<Module<'c>>,
    targets: Kept<Target<'c>>,
    /// Where another run is told what a module and a target reach, by the texts of them alone.
    parts: Parts<'c>,
}

impl<'c> Held<'c> {
    /// What nothing was read into yet, with what `cx` keeps for this gate: another gate that asks
    /// what a module reaches is told what this one read.
    pub(crate) fn of(cx: &'c Context) -> Self {
        Held {
            parts: cx.parts(GATE.name()),
            ..Held::default()
        }
    }
}

type Kept<V> = HashMap<String, Arc<V>>;

/// Each of `asked` by its name: what `held` has of that name where `same` says it was read from the
/// same, and else a reading of it, which `held` keeps. The readings are made over the workers the
/// run is given.
fn read_once<Q: Sync, V: Send + Sync>(
    held: &mut Kept<V>,
    asked: Vec<(String, Q)>,
    same: impl Fn(&V, &Q) -> bool,
    read: impl Fn(&Q) -> Result<V, String> + Sync,
) -> Result<BTreeMap<String, Arc<V>>, String> {
    let fresh: Vec<&(String, Q)> = asked
        .iter()
        .filter(|(name, of)| !held.get(name).is_some_and(|had| same(had, of)))
        .collect();
    let made = par_map(&fresh, |(name, of)| pyre::reading(name, || read(of)));
    for ((name, _), value) in fresh.into_iter().zip(made) {
        held.insert(name.clone(), Arc::new(value?));
    }
    Ok(asked
        .into_iter()
        .map(|(name, _)| {
            let value = Arc::clone(&held[&name]);
            (name, value)
        })
        .collect())
}

/// An inline module: the names of those that hold it and its own, outermost first, and its span
/// with the attributes on it.
type Inline = (Vec<String>, usize, usize);

/// One file of a tree: its text, and what the walk of the targets and the population take from it.
struct File<'c> {
    file: &'c SourceFile,
    source: &'c str,
    decls: Vec<Decl>,
    /// Its outermost inline test modules ([`inline_test_modules`]).
    inline: Vec<Inline>,
}

impl<'c> File<'c> {
    /// The file read; its text is blanked only where something in it may be read there.
    fn read(file: &'c SourceFile, source: &'c str) -> Result<Self, String> {
        let decls = if MOD_DECL_HINT.is_match(source) {
            let kept = || file.stripped(Literals::Keep).map_err(|e| e.to_string());
            declared(blanked(file)?, kept)?
        } else {
            Vec::new()
        };
        let inline = if source.contains("test") && INLINE_MOD.is_match(source) {
            inline_test_modules(blanked(file)?)
        } else {
            Vec::new()
        };
        Ok(File {
            file,
            source,
            decls,
            inline,
        })
    }
}

/// The text of a file with comments and literal bodies blanked.
fn blanked(file: &SourceFile) -> Result<&str, String> {
    file.stripped(Literals::Blank).map_err(|e| e.to_string())
}

/// The files a walk may read, by path.
#[derive(Default)]
pub struct Tree<'c> {
    files: BTreeMap<String, Arc<File<'c>>>,
}

impl<'c> Tree<'c> {
    /// The files of `corpus` at `paths`, those `held` has of the same text taken from it.
    pub(crate) fn read(
        corpus: &'c Corpus,
        paths: impl IntoIterator<Item = String>,
        held: &mut Held<'c>,
    ) -> Result<Self, String> {
        let mut asked = Vec::new();
        for path in paths {
            let file = corpus
                .file(&path)
                .ok_or_else(|| format!("{path}: no such file"))?;
            asked.push((path, (file, file.text().map_err(|e| e.to_string())?)));
        }
        let files = read_once(
            &mut held.files,
            asked,
            |had, (_, source)| had.source == *source,
            |(file, source)| File::read(file, source),
        )?;
        Ok(Tree { files })
    }

    /// Every file of the corpus, read for this tree alone.
    pub fn whole(corpus: &'c Corpus) -> Result<Self, String> {
        let paths = corpus.files().iter().map(|f| f.path().to_string());
        Tree::read(corpus, paths, &mut Held::default())
    }

    fn has(&self, path: &str) -> bool {
        self.files.contains_key(path)
    }

    fn blanked(&self, path: &str) -> Result<&'c str, String> {
        let read = self
            .files
            .get(path)
            .ok_or_else(|| format!("{path}: no such file"))?;
        blanked(read.file)
    }
}

/// The modules of the population by path, each as its text with comments and literal bodies
/// blanked.
pub type Population<'c> = BTreeMap<String, &'c str>;

/// The population of the files at `paths`, read from the tree.
pub fn population<'c>(tree: &Tree<'c>, paths: &[String]) -> Result<Population<'c>, String> {
    par_map(paths, |path| Ok((path.clone(), tree.blanked(path)?)))
        .into_iter()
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
fn inline_test_modules(text: &str) -> Vec<Inline> {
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
    for (path, read) in tree
        .files
        .iter()
        .filter(|(_, read)| !read.inline.is_empty())
    {
        let krate = owner(path, crates);
        if !crates.contains(&krate) || !path.ends_with(".rs") || is_test_path(below(path, &krate)) {
            continue;
        }
        let text = blanked(read.file)?;
        for (chain, head, end) in &read.inline {
            let module = format!("{path}{INLINE_SEP}{}", chain.join(INLINE_SEP));
            out.insert(module, &text[*head..*end]);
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
) -> BTreeMap<String, Vec<Placement>> {
    let mut starts: BTreeSet<String> = roots.iter().cloned().collect();
    for path in tree.files.keys() {
        let krate = owner(path, crates);
        if path.ends_with(".rs") && TARGET_ROOT.match_(below(path, &krate)).is_some() {
            starts.insert(path.clone());
        }
    }
    let mut found: BTreeMap<String, BTreeSet<Placement>> = BTreeMap::new();
    // The modules each file already is in a target: a file that would be in one of them again,
    // or below one of them (a `#[path]` that leads back up its own tree), is not walked twice.
    let mut seen: HashMap<(String, String), Vec<ModPath>> = HashMap::new();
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
        let here = py::dirname(&path);
        let own = if owns {
            here.clone()
        } else {
            let base = py::basename(&path);
            py::join(&here, &base[..base.len() - ".rs".len()])
        };
        for (name, inline, attr) in &tree.files[&path].decls {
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
    found
        .into_iter()
        .map(|(path, places)| (path, places.into_iter().collect()))
        .collect()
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

/// One module of the population, as the reach reads it: each part when it is first asked for, since
/// a run that is told what a target reaches asks for none of its items.
struct Module<'c> {
    text: &'c str,
    digest: ObjectId,
    items: OnceLock<BTreeMap<String, Vec<(usize, usize)>>>,
    mods: OnceLock<Vec<(usize, usize)>>,
    own: OnceLock<Sources>,
}

impl<'c> Module<'c> {
    fn read(text: &'c str) -> Self {
        Module {
            text,
            digest: ObjectId::of_blob(text.as_bytes()),
            items: OnceLock::new(),
            mods: OnceLock::new(),
            own: OnceLock::new(),
        }
    }

    fn items(&self) -> &BTreeMap<String, Vec<(usize, usize)>> {
        self.items.get_or_init(|| items_of(self.text))
    }

    fn mods(&self) -> &[(usize, usize)] {
        self.mods.get_or_init(|| inline_mods(self.text))
    }

    /// What its own text reaches.
    fn own(&self) -> Sources {
        *self.own.get_or_init(|| of_module(self.text))
    }
}

/// The modules of the population one target holds, by their paths in it.
type Modules<'c> = BTreeMap<ModPath, Arc<Module<'c>>>;

/// A module of the population where its target puts it.
struct Place<'t, 'c> {
    at: &'t ModPath,
    module: &'t Module<'c>,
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
    modules: &Modules,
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
fn refs_in(place: &Place, modules: &Modules, a: usize, b: usize) -> Vec<(ModPath, String)> {
    let mut out = Vec::new();
    let module = place.module;
    let part = &module.text[a..b];
    for m in USE_DECL.finditer(part) {
        let depth = depth_at(module.mods(), a + m.start());
        for segs in expand_use(m.g(1)) {
            if let Some(hit) = resolve(&segs, place.at, depth, modules) {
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
            let depth = depth_at(module.mods(), a + m.start());
            if let Some(hit) = resolve(&segs, place.at, depth, modules) {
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
    modules: &Modules,
) -> Vec<(ModPath, String)> {
    let mut out = Vec::new();
    for (module, item) in refs {
        let items = modules[&module].items();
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

/// One target as it was read: its modules, and the sources the imports of each reach in it.
struct Target<'c> {
    modules: Modules<'c>,
    reach: BTreeMap<ModPath, Sources>,
}

impl<'c> Target<'c> {
    /// All that decides what the imports of its modules reach: where each is and its text.
    fn said(modules: &Modules) -> Option<String> {
        let each = modules.iter().map(|(at, m)| (at, m.digest.to_string()));
        serde_json::to_string(&each.collect::<Vec<_>>()).ok()
    }

    /// Whether it was read from the modules given, each at the same path.
    fn holds(&self, modules: &Modules<'c>) -> bool {
        self.modules.len() == modules.len()
            && self
                .modules
                .iter()
                .zip(modules)
                .all(|((at, had), (path, module))| at == path && Arc::ptr_eq(had, module))
    }
}

/// The sources the imports of each module of a target reach in it.
fn imported(modules: &Modules) -> BTreeMap<ModPath, Sources> {
    let mut places: Vec<Place> = Vec::new();
    for (at, module) in modules {
        // The paths below a module's are one run after it in the order of the map.
        let children: BTreeSet<&String> = modules
            .range(at.clone()..)
            .map(|(path, _)| path)
            .take_while(|path| path.starts_with(at))
            .filter(|path| path.len() == at.len() + 1)
            .filter_map(|path| path.last())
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
            at,
            module,
            child_path,
            imports: Vec::new(),
        };
        let refs = refs_in(&place, modules, 0, module.text.len());
        place.imports = taken(refs, module.text, &referred(module.text), modules);
        places.push(place);
    }

    type Key = (ModPath, String);
    let mut keys: HashMap<Key, usize> = HashMap::new();
    let mut reach: Vec<Sources> = Vec::new();
    let mut edges: Vec<BTreeSet<Key>> = Vec::new();
    for place in &places {
        let module = place.module;
        let imported: BTreeSet<&str> = place.imports.iter().map(|(_, i)| i.as_str()).collect();
        for (name, spans) in module.items() {
            let key = (place.at.clone(), name.clone());
            let text = spans
                .iter()
                .map(|(a, b)| &module.text[*a..*b])
                .collect::<Vec<_>>()
                .join("\n");
            let refs = referred(&text);
            let mut out: BTreeSet<Key> = BTreeSet::new();
            for (a, b) in spans {
                let hits = refs_in(place, modules, *a, *b);
                out.extend(taken(hits, &text, &refs, modules));
            }
            let others: BTreeSet<&str> = module
                .items()
                .keys()
                .map(String::as_str)
                .filter(|n| n != name)
                .collect();
            for n in named(&text, &refs, &others) {
                out.insert((place.at.clone(), n));
            }
            let refer = named(&text, &refs, &imported);
            for (m, i) in &place.imports {
                if refer.contains(i) {
                    out.insert((m.clone(), i.clone()));
                }
            }
            out.remove(&key);
            keys.insert(key, reach.len());
            reach.push(direct(&text));
            edges.push(out);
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
    places
        .iter()
        .map(|place| {
            let taken = place
                .imports
                .iter()
                .filter_map(|import| keys.get(import))
                .fold(0, |all, at| all | reach[*at]);
            (place.at.clone(), taken)
        })
        .collect()
}

/// The sources each module of the population reaches, by path. `tree` is every file the walk
/// of the targets may read, `crates` the covered ones and `roots` the target paths the
/// manifests name. A module and a target `held` has of the same text are taken from it.
pub(crate) fn reach_of<'c>(
    files: &Population<'c>,
    tree: &Tree,
    crates: Option<&[String]>,
    roots: &[String],
    held: &mut Held<'c>,
) -> Result<BTreeMap<String, Vec<&'static str>>, String> {
    let known = known_crates(files.keys(), crates);
    let modules = read_once(
        &mut held.modules,
        files.iter().map(|(p, text)| (p.clone(), *text)).collect(),
        |had, text| had.text == *text,
        |text| Ok(Module::read(text)),
    )?;
    let walked = placements(tree, &known, roots);

    // A place the walk found comes before one read from a path, so a file placed by its path
    // alone never takes the module of one a declaration placed.
    let mut targets: BTreeMap<String, Modules> = BTreeMap::new();
    let mut spots: Vec<(&str, String, ModPath)> = Vec::new();
    for walk in [true, false] {
        for (path, module) in &modules {
            let found: Vec<Placement> = if walk {
                walked.get(path).cloned().unwrap_or_default()
            } else if walked.contains_key(path) {
                Vec::new()
            } else {
                derived_place(path, &owner(path, &known), tree)
                    .into_iter()
                    .collect()
            };
            for (target, at) in found {
                let claimed = targets
                    .entry(target.clone())
                    .or_default()
                    .entry(at.clone())
                    .or_insert_with(|| Arc::clone(module));
                if Arc::ptr_eq(claimed, module) {
                    spots.push((path, target, at));
                }
            }
        }
    }
    let targets: Vec<(String, Modules)> = targets.into_iter().collect();
    // Kept as its entries: a path in a target is no name JSON gives a key.
    let told = held.parts.of_each(&targets, Target::said, |name, modules| {
        let same = held.targets.get(name).filter(|had| had.holds(modules));
        let reach = same.map_or_else(|| imported(modules), |had| had.reach.clone());
        Some(reach.into_iter().collect::<Vec<(ModPath, Sources)>>())
    });
    let mut told: HashMap<String, Vec<(ModPath, Sources)>> = told.into_iter().collect();
    for (name, modules) in targets {
        let reach = told.remove(&name).unwrap_or_default();
        if held
            .targets
            .get(&name)
            .is_some_and(|had| had.holds(&modules))
        {
            continue;
        }
        let target = Target {
            modules,
            reach: reach.into_iter().collect(),
        };
        held.targets.insert(name, Arc::new(target));
    }
    let asked: Vec<(String, Arc<Module>)> = modules
        .iter()
        .map(|(path, module)| (path.clone(), Arc::clone(module)))
        .collect();
    let own = held.parts.of_each(
        &asked,
        |module| Some(module.digest.to_string()),
        |_, module| Some(module.own()),
    );
    let mut reach: BTreeMap<String, Sources> = own.into_iter().collect();
    for (path, target, at) in &spots {
        *reach.entry(path.to_string()).or_default() |= held.targets[target].reach[at];
    }
    Ok(reach
        .into_iter()
        .map(|(path, sources)| (path, source_names(sources)))
        .collect())
}

/// What the test modules of a tree reach, and the crates they are of.
pub(crate) struct Reached {
    pub(crate) reach: BTreeMap<String, Vec<&'static str>>,
    crates: Vec<String>,
}

impl Reached {
    /// The reading of a tree; a tree of no test module is refused, since the gate would pass
    /// everything over it.
    pub(crate) fn of<'c>(corpus: &'c Corpus, held: &mut Held<'c>) -> Result<Self, String> {
        Self::below(corpus, "crates", held)
    }

    /// The reading of the tree below `dir` alone, a crate or a directory of them.
    pub(crate) fn below<'c>(
        corpus: &'c Corpus,
        dir: &str,
        held: &mut Held<'c>,
    ) -> Result<Self, String> {
        let t = tracked(corpus, dir, held)?;
        if t.files.is_empty() {
            return Err("read no test module; the gate lost its subject".to_string());
        }
        let mut reach = reach_of(&t.files, &t.tree, Some(&t.crates), &t.roots, held)?;
        for (path, sources) in &mut reach {
            if in_bench(path, &t.crates) {
                *sources = of_bench(sources, t.files[path]);
            }
        }
        Ok(Self {
            reach,
            crates: t.crates,
        })
    }

    /// The modules that reach the host from outside the system layer's place, each owed a move.
    pub(crate) fn owed(&self) -> impl Iterator<Item = (&str, &[&'static str])> {
        self.reach
            .iter()
            .filter(|(path, sources)| !sources.is_empty() && !in_place(path, &self.crates))
            .map(|(path, sources)| (path.as_str(), sources.as_slice()))
    }

    /// The modules of the unit layer: outside the place, and reaching nothing of the host.
    fn unit(&self) -> impl Iterator<Item = &str> {
        self.reach
            .iter()
            .filter(|(path, sources)| sources.is_empty() && !in_place(path, &self.crates))
            .map(|(path, _)| path.as_str())
    }

    fn placed(&self) -> usize {
        self.reach
            .keys()
            .filter(|path| in_place(path, &self.crates))
            .count()
    }

    fn owner(&self, path: &str) -> String {
        owner(path, &self.crates)
    }
}

/// Every module of `here` that is owed a move and was not in `base`, the tree it stands on, both
/// read by one reader: one that reaches a source it did not, and a new one. A module that takes a
/// new name in its crate is none: a crate's new modules are let through where as many of its modules
/// that were owed are gone, and reach nothing those did not. One that is clean now and still there
/// makes room for none.
pub(crate) fn judge(here: &Reached, base: &Reached) -> Vec<String> {
    let mut found = Vec::new();
    let mut fresh: BTreeMap<String, Vec<(&str, &[&'static str])>> = BTreeMap::new();
    for (path, sources) in here.owed() {
        let Some(before) = base.reach.get(path) else {
            fresh
                .entry(here.owner(path))
                .or_default()
                .push((path, sources));
            continue;
        };
        let gained: Vec<&str> = sources
            .iter()
            .copied()
            .filter(|source| !before.contains(source))
            .collect();
        if !gained.is_empty() {
            found.push(format!(
                "`{path}` reaches {}, which it did not",
                gained.join(", ")
            ));
        }
    }
    for (krate, modules) in fresh {
        let gone: Vec<&[&'static str]> = base
            .owed()
            .filter(|(path, _)| !here.reach.contains_key(*path) && base.owner(path) == krate)
            .map(|(_, sources)| sources)
            .collect();
        let known = |source: &&str| gone.iter().any(|sources| sources.contains(source));
        let renamed = modules.len() <= gone.len()
            && modules.iter().all(|(_, sources)| sources.iter().all(known));
        if !renamed {
            let named: Vec<String> = modules
                .iter()
                .map(|(path, sources)| format!("`{path}` reaches {}", sources.join(", ")))
                .collect();
            found.push(format!(
                "{krate} has {} new module(s) that reach the host outside its {PLACE}, and {} gone: {}",
                modules.len(),
                gone.len(),
                named.join("; ")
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

pub(crate) fn tracked<'c>(
    corpus: &'c Corpus,
    dir: &str,
    held: &mut Held<'c>,
) -> Result<Tracked<'c>, String> {
    let paths = corpus.under(dir);
    let mut manifests: Vec<(&str, &str)> = Vec::new();
    for path in &paths {
        if path.ends_with("/Cargo.toml") {
            let text = corpus.text(path).map_err(|e| e.to_string())?.unwrap_or("");
            manifests.push((path.as_str(), text));
        }
    }
    let crates = covered_crates(manifests.iter().copied());
    let covered: HashSet<&str> = crates.iter().map(String::as_str).collect();
    let rust: Vec<String> = paths
        .iter()
        .filter(|p| p.ends_with(".rs"))
        .cloned()
        .collect();
    let tree = Tree::read(corpus, rust, held)?;
    let tests: Vec<String> = tree
        .files
        .keys()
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

/// The tree read, and judged against the tree it left `base` at where that is named.
fn check(cx: &Context, base: Option<&str>) -> Report {
    let corpus = match cx.corpus() {
        Ok(corpus) => corpus,
        Err(e) => return failed(e),
    };
    let before = match base.map(|named| base_tree::of(cx, named)).transpose() {
        Ok(before) => before,
        Err(e) => return failed(e),
    };
    let mut held = Held::of(cx);
    let here = match Reached::of(corpus, &mut held) {
        Ok(here) => here,
        Err(e) => return failed(format!("this tree: {e}")),
    };
    let mut report = Report::default();
    let counted = match &before {
        None => "counted against no tree, which --base names".to_string(),
        Some((commit, before)) => {
            let base = match Reached::of(before, &mut held) {
                Ok(base) => base,
                Err(e) => return failed(format!("the base {commit}: {e}")),
            };
            let found = judge(&here, &base);
            if !found.is_empty() {
                report.code = 1;
                report.err(format!(
                    "deterministic-test-layer: FAIL -- a test module reaches the host outside the \
                     system layer's place, and did not at {commit}:"
                ));
                for f in &found {
                    report.err(format!("  - {f}"));
                }
                report.err(format!(
                    "  Move it to the simulated world, a clock that stands, the model checker or a \
                     seed, or to its crate's {PLACE} where the host is its subject: \
                     docs/design/system-test-place.md, section 2."
                ));
                return report;
            }
            format!("{} at {commit}", base.owed().count())
        }
    };
    report.out(format!(
        "deterministic-test-layer: ok -- {} test module(s) of {} crate(s): {} in the unit layer, {} \
         in a crate's {PLACE}, {} owed a move, {counted}",
        here.reach.len(),
        here.reach
            .keys()
            .map(|path| here.owner(path))
            .collect::<HashSet<_>>()
            .len(),
        here.unit().count(),
        here.placed(),
        here.owed().count()
    ));
    report
}

/// The modules owed a move, each with what it reaches.
fn print_owed(corpus: &Corpus) -> Report {
    let here = match Reached::of(corpus, &mut Held::default()) {
        Ok(here) => here,
        Err(e) => return failed(e),
    };
    let mut report = Report::default();
    for (path, sources) in here.owed() {
        report.out(format!("{path}\t{}", sources.join(",")));
    }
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
    let mut held = Held::default();
    let tree = Tree::read(&corpus, paths.clone(), &mut held).unwrap_or_default();
    let files = population(&tree, &paths).unwrap_or_default();
    let reach = reach_of(&files, &tree, None, &[], &mut held).unwrap_or_default();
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

/// The reading of a tree of one or two crates, each file a path and its text.
fn fixture_reached(files: &[(&str, &str)]) -> Result<Reached, String> {
    let manifests = ["crates/a/Cargo.toml", "crates/b/Cargo.toml"];
    let texts = manifests
        .iter()
        .map(|path| (*path, "[package]\n"))
        .chain(files.iter().copied());
    Reached::of(&Corpus::in_memory(texts), &mut Held::default())
}

/// The judgement of a tree against the one it stands on.
fn judge_cases() -> Vec<Case> {
    const CLOCK: &str = "fn t() {\n    std::time::Instant::now();\n}\n";
    const BOTH: &str =
        "fn t() {\n    std::time::Instant::now();\n    std::net::UdpSocket::bind;\n}\n";
    const QUIET: &str = "fn t() {}\n";
    const THREADS: &str = "fn t() {\n    std::time::Instant::now();\n    \
        std::thread::scope(|s| {\n        s.spawn(|| {});\n    });\n}\n";
    // A comment and a text that only name a verdict are none, and a step that cannot go on is none.
    const STEPS: &str = "// assert!(a)\nfn t() {\n    println!(\"panic!(a)\");\n    \
        std::thread::spawn(|| {}).join().expect(\"it ends\");\n}\n";
    const HOLDS: &str = "fn t() {\n    std::time::Instant::now();\n    assert_eq!(1, 1);\n}\n";
    const INLINE: &str = "#[cfg(test)]\nmod tests {\n    fn t() {\n        \
        std::thread::spawn(|| {});\n    }\n}\n";
    const TAKES: &str = "#[path = \"../system/files/host.rs\"]\nmod host;\n\n\
        fn t() {\n    host::stamp();\n}\n";
    const STAMP: &str = "pub fn stamp() {\n    std::time::Instant::now();\n}\n";
    let (clocked, quiet, new) = (
        ("crates/a/tests/clocked.rs", CLOCK),
        ("crates/a/tests/quiet.rs", QUIET),
        ("crates/a/tests/new.rs", CLOCK),
    );
    let placed = ("crates/a/tests/system/files/host.rs", STAMP);
    let inner_bench = "crates/a/src/tests/benches/cost.rs";
    let before = [clocked, quiet];
    let found = |after: &[(&str, &str)]| -> Py {
        match (fixture_reached(&before), fixture_reached(after)) {
            (Ok(base), Ok(here)) => Py::strs(&judge(&here, &base)),
            (Err(why), _) | (_, Err(why)) => Py::s(&why),
        }
    };
    let new_in = |krate: &str, n: usize, gone: usize, named: &str| {
        Py::strs(&[format!(
            "{krate} has {n} new module(s) that reach the host outside its tests/system/, and \
             {gone} gone: {named}"
        )])
    };
    let none = || Py::strs::<&str>(&[]);
    vec![
        ("CONTROL: the same tree is green", found(&before), none()),
        (
            "a module that leaves, or reaches nothing any more, is green",
            Py::Tuple(vec![found(&[quiet]), found(&[(clocked.0, QUIET), quiet])]),
            Py::Tuple(vec![none(), none()]),
        ),
        (
            "a new module that reaches the host outside the place is refused",
            found(&[clocked, quiet, new]),
            new_in("crates/a", 1, 0, "`crates/a/tests/new.rs` reaches clock"),
        ),
        (
            "a new inline test module of a product file is refused as any other",
            found(&[clocked, quiet, ("crates/a/src/lib.rs", INLINE)]),
            new_in(
                "crates/a",
                1,
                0,
                "`crates/a/src/lib.rs::tests` reaches thread",
            ),
        ),
        (
            "a unit module that reaches the host is refused",
            found(&[clocked, (quiet.0, CLOCK)]),
            Py::strs(&["`crates/a/tests/quiet.rs` reaches clock, which it did not"]),
        ),
        (
            "a module owed a move that reaches one more source is refused",
            found(&[(clocked.0, BOTH), quiet]),
            Py::strs(&["`crates/a/tests/clocked.rs` reaches socket, which it did not"]),
        ),
        (
            "a module in the place may reach the host",
            found(&[clocked, quiet, placed]),
            none(),
        ),
        (
            "a module outside the place that takes a file of it is refused",
            found(&[clocked, quiet, placed, ("crates/a/tests/it/main.rs", TAKES)]),
            new_in(
                "crates/a",
                1,
                0,
                "`crates/a/tests/it/main.rs` reaches clock",
            ),
        ),
        (
            "a bench may read the clock and start threads, and nothing else of the host",
            Py::Tuple(vec![
                found(&[clocked, quiet, ("crates/a/benches/cost.rs", CLOCK)]),
                found(&[clocked, quiet, ("crates/a/benches/cost.rs", THREADS)]),
                found(&[clocked, quiet, ("crates/a/benches/cost.rs", BOTH)]),
            ]),
            Py::Tuple(vec![
                none(),
                none(),
                new_in(
                    "crates/a",
                    1,
                    0,
                    "`crates/a/benches/cost.rs` reaches socket",
                ),
            ]),
        ),
        (
            "a bench that starts threads judges nothing, and one on one thread may hold what it \
             measured",
            Py::Tuple(
                [
                    "assert!(n > 0)",
                    "debug_assert_eq!(n, 1)",
                    "panic!()",
                    "std::process::exit(1)",
                ]
                .iter()
                .map(|verdict| {
                    let judges = format!("{THREADS}fn held() {{\n    {verdict};\n}}\n");
                    found(&[clocked, quiet, ("crates/a/benches/cost.rs", &judges)])
                })
                .chain([
                    found(&[clocked, quiet, ("crates/a/benches/cost.rs", HOLDS)]),
                    found(&[clocked, quiet, ("crates/a/benches/cost.rs", STEPS)]),
                ])
                .collect(),
            ),
            Py::Tuple(
                (0..4)
                    .map(|_| {
                        new_in(
                            "crates/a",
                            1,
                            0,
                            "`crates/a/benches/cost.rs` reaches threads beside a verdict of its own",
                        )
                    })
                    .chain([none(), none()])
                    .collect(),
            ),
        ),
        (
            "a bench among the unit tests is one by its directory, and by no name of its own",
            Py::Tuple(vec![
                found(&[clocked, quiet, (inner_bench, CLOCK)]),
                found(&[clocked, quiet, (inner_bench, THREADS)]),
                found(&[clocked, quiet, (inner_bench, BOTH)]),
                found(&[clocked, quiet, ("crates/a/src/tests/benches.rs", CLOCK)]),
            ]),
            Py::Tuple(vec![
                none(),
                none(),
                new_in("crates/a", 1, 0, &format!("`{inner_bench}` reaches socket")),
                new_in(
                    "crates/a",
                    1,
                    0,
                    "`crates/a/src/tests/benches.rs` reaches clock",
                ),
            ]),
        ),
        (
            "a path that only looks like the place is none",
            found(&[clocked, quiet, ("crates/a/src/tests/system/near.rs", CLOCK)]),
            new_in(
                "crates/a",
                1,
                0,
                "`crates/a/src/tests/system/near.rs` reaches clock",
            ),
        ),
        (
            "a module that takes a new name in its crate is green",
            found(&[quiet, new]),
            none(),
        ),
        (
            "one that takes a new name and reaches one more source is refused",
            found(&[quiet, (new.0, BOTH)]),
            new_in(
                "crates/a",
                1,
                1,
                "`crates/a/tests/new.rs` reaches clock, socket",
            ),
        ),
        (
            "two for one gone are refused",
            found(&[quiet, new, ("crates/a/tests/second.rs", CLOCK)]),
            new_in(
                "crates/a",
                2,
                1,
                "`crates/a/tests/new.rs` reaches clock; `crates/a/tests/second.rs` reaches clock",
            ),
        ),
        (
            "a module made clean makes no room for a new one",
            found(&[(clocked.0, QUIET), quiet, new]),
            new_in("crates/a", 1, 0, "`crates/a/tests/new.rs` reaches clock"),
        ),
        (
            "a module that moves to another crate is new there",
            found(&[quiet, ("crates/b/tests/clocked.rs", CLOCK)]),
            new_in(
                "crates/b",
                1,
                0,
                "`crates/b/tests/clocked.rs` reaches clock",
            ),
        ),
        (
            "a tree of no test module is refused, never a pass",
            found(&[]),
            Py::s("read no test module; the gate lost its subject"),
        ),
        (
            "each module is of the unit layer, of the place or owed a move",
            match fixture_reached(&[clocked, quiet, placed]) {
                Ok(here) => Py::Tuple(vec![
                    Py::strs(&here.unit().collect::<Vec<_>>()),
                    Py::s(&here.placed().to_string()),
                    Py::strs(&here.owed().map(|(path, _)| path).collect::<Vec<_>>()),
                ]),
                Err(why) => Py::s(&why),
            },
            Py::Tuple(vec![
                Py::strs(&[quiet.0]),
                Py::s("1"),
                Py::strs(&[clocked.0]),
            ]),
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
    let tree = Tree::whole(&corpus).unwrap_or_default();
    let placed = placements(&tree, &crates, &[]);
    let it = "crates/wz-integration-tests/tests/";
    let session = "crates/wz-session-core/";
    let pathed = Corpus::in_memory([
        ("crates/x/check/entry.rs", "mod util;\n"),
        ("crates/x/check/util.rs", ""),
    ]);
    let pathed_placed = placements(
        &Tree::whole(&pathed).unwrap_or_default(),
        &["crates/x".to_string()],
        &["crates/x/check/entry.rs".to_string()],
    );
    let none = Tree::default();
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
    let tree = Tree::whole(&corpus).unwrap_or_default();
    let files = population(&tree, &layout_population()).unwrap_or_default();
    let crates = layout_crates();
    reach_of(&files, &tree, Some(&crates), &[], &mut Held::default()).unwrap_or_default()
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
            "the host's generator is the host's randomness",
            of("fn t() {\n    let id: u8 = rand::thread_rng().gen();\n}\n"),
            Py::strs(&["random"]),
        ),
        (
            "a draw from the host's generator by its short form is too",
            of("fn t() {\n    let id: u8 = rand::random();\n}\n"),
            Py::strs(&["random"]),
        ),
        (
            "a generator seeded from the host is too",
            of("fn t() {\n    let mut rng = StdRng::from_entropy();\n}\n"),
            Py::strs(&["random"]),
        ),
        (
            "CONTROL: a generator made from a seed the test names draws the same in every run",
            of("use rand::{rngs::StdRng, SeedableRng};\nfn t() {\n    let mut rng = StdRng::seed_from_u64(7);\n}\n"),
            Py::strs::<&str>(&[]),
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
            "CONTROL: a field that counts a role's workers starts none",
            of("fn t() {\n    assert_eq!(read().worker_threads, 2);\n}\n"),
            Py::strs::<&str>(&[]),
        ),
        (
            "a reading of the system's date is the wall clock",
            of("fn t() {\n    let _ = std::time::SystemTime::now();\n}\n"),
            Py::strs(&["clock"]),
        ),
        (
            "the time since the epoch is the wall clock",
            of("fn t() {\n    let _ = SystemTime::UNIX_EPOCH.elapsed();\n}\n"),
            Py::strs(&["clock"]),
        ),
        (
            "CONTROL: an instant built from the epoch is no reading of a clock",
            of("fn t() {\n    let at = SystemTime::UNIX_EPOCH + Duration::from_secs(5);\n}\n"),
            Py::strs::<&str>(&[]),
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

/// The threads a test starts by a name that is not the standard library's written whole: through a
/// `use`, and through this workspace's own doors, whose thread the model checker schedules inside a
/// scenario it runs and the host schedules everywhere else.
fn own_thread_cases() -> Vec<Case> {
    let of = |text: &str| Py::strs(&source_names(of_module(text)));
    let thread = || Py::strs(&["thread"]);
    let none = || Py::strs::<&str>(&[]);
    const JOINED: &str = "wz_host_sync::spawn_fn(|| ()).expect(\"a thread\").join();";
    const SEARCH: &str = "fn search(run: impl Fn() + Send + 'static) {\n    \
        wz_host_sync::model::check_with(SEARCH, move || run());\n}\n";
    let test = |body: &str| format!("#[test]\nfn t() {{\n    {body}\n}}\n");
    let helped = |body: &str| {
        let caller = format!("mod held;\n\n{}", test(body));
        let held = format!("pub fn joined() {{\n    {JOINED}\n}}\n");
        let files = [
            ("crates/a/tests/it/main.rs", caller.as_str()),
            ("crates/a/tests/it/held.rs", held.as_str()),
        ];
        match fixture_reached(&files) {
            Ok(here) => sources_of(&here.reach, files[0].0),
            Err(why) => Py::s(&why),
        }
    };
    vec![
        (
            "a thread started and joined in one expression is one of the test's own",
            of(&test(JOINED)),
            thread(),
        ),
        (
            "and one whose join an assertion holds",
            of(&test(
                "assert_eq!(wz_host_sync::spawn_fn(|| ()).map(|own| own.join()), Ok(()));",
            )),
            thread(),
        ),
        (
            "a platform's door is the same thread",
            of(&format!(
                "use wz_platform::os;\n{}",
                test("os::spawn(|| ()).unwrap().0.join();")
            )),
            thread(),
        ),
        (
            "a thread by the names a `use` binds is the host's",
            Py::Tuple(vec![
                of(&format!(
                    "use std::thread as host;\n{}",
                    test("host::spawn(|| ()).join().unwrap();")
                )),
                of(&format!(
                    "use std::thread::{{scope, JoinHandle}};\n{}",
                    test("scope(|own| own.spawn(|| ()).join().unwrap());")
                )),
            ]),
            Py::Tuple(vec![thread(), thread()]),
        ),
        (
            "a helper of the test's that starts one brings it",
            of(&format!(
                "fn joined() {{\n    {JOINED}\n}}\n{}",
                test("joined();")
            )),
            thread(),
        ),
        (
            "and so does one of another module",
            helped("held::joined();"),
            thread(),
        ),
        (
            "CONTROL: a thread of a scenario the model checker runs is the checker's",
            Py::Tuple(vec![
                of(&test(&format!(
                    "wz_host_sync::model::check(|| {{ {JOINED} }});"
                ))),
                of(&test(&format!(
                    "let run = || {{ {JOINED} }};\n    wz_host_sync::model::check(run);"
                ))),
                of(&format!(
                    "use wz_host_sync::model;\nfn run() {{\n    {JOINED}\n}}\n{}",
                    test("assert!(model::check_with(SEARCH, || run()) > 1);")
                )),
            ]),
            Py::Tuple(vec![none(), none(), none()]),
        ),
        (
            "CONTROL: so is one of a scenario a function hands on to the checker",
            Py::Tuple(vec![
                of(&format!(
                    "{SEARCH}{}",
                    test(&format!("search(|| {{ {JOINED} }});"))
                )),
                helped("wz_host_sync::model::check(held::joined);"),
            ]),
            Py::Tuple(vec![none(), none()]),
        ),
        (
            "a thread beside the scenario is the host's",
            of(&format!(
                "{SEARCH}{}",
                test(&format!("search(|| ());\n    {JOINED}"))
            )),
            thread(),
        ),
        (
            "CONTROL: a helper no test calls starts none",
            of(&format!(
                "fn joined() {{\n    {JOINED}\n}}\n{}",
                test("assert!(true);")
            )),
            none(),
        ),
    ]
}

/// Every expectation of the selftest, in its order.
fn cases() -> Vec<Case> {
    let mut all = reach_cases();
    all.extend(judge_cases());
    all.extend(syntax_cases());
    all.extend(placement_cases());
    all.extend(layout_reach_cases());
    all.extend(manifest_cases());
    all.extend(inline_cases());
    all.extend(needle_cases());
    all.extend(runtime_clock_cases());
    all.extend(own_thread_cases());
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

/// The inline test modules of product files, and what they reach.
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
    let tree = Tree::whole(&corpus).unwrap_or_default();
    let crates = [
        "crates/wz-other".to_string(),
        "crates/wz-session-core".to_string(),
    ];
    let inline = inline_files(&tree, &crates).unwrap_or_default();
    let module = |chain: &str| format!("{held}{INLINE_SEP}{chain}");
    let other = |chain: &str| format!("crates/wz-other/src/held.rs{INLINE_SEP}{chain}");
    let tests_text = inline.get(&module("tests")).copied().unwrap_or("");
    let mut reads = Held::default();
    let reach = reach_of(&inline, &tree, Some(&crates[..]), &[], &mut reads).unwrap_or_default();
    let chains: Vec<Py> = tree
        .blanked(held)
        .map(inline_test_modules)
        .unwrap_or_default()
        .iter()
        .map(|(chain, _, _)| Py::module(chain))
        .collect();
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
    Arg::flag(&["--owed"], "owed")
        .help("print each module outside the system layer that reaches a source, and which"),
    base_tree::ARG,
])
.description(
    "R4730 (no register item) -- a unit test module reaches no wall clock, no host socket, no",
)
.groups(&[Group {
    dests: &["check", "selftest", "owed"],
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

    /// What the push hook and the check before a submission ask, with the commit they name.
    #[cfg(test)]
    fn lane_forms(&self) -> &'static [&'static [&'static str]] {
        &[&["--check", "--base", "HEAD"]]
    }

    fn check(&self, cx: &Context) -> Report {
        check(cx, None)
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
        if args.flag("owed") {
            return match cx.corpus() {
                Ok(corpus) => print_owed(corpus),
                Err(e) => failed(e),
            };
        }
        check(cx, base_tree::named(&args))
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
    fn deterministic_test_layer_reads_a_thread_by_what_its_name_means() {
        holds(own_thread_cases());
    }

    #[test]
    fn deterministic_test_layer_judges_a_tree_against_the_one_it_stands_on() {
        holds(judge_cases());
    }

    /// A module the change left alone (`hears`) reaches less by one it takes from, so its target is
    /// read again, and nothing else is.
    #[test]
    fn deterministic_test_layer_reads_once_what_two_trees_hold_alike() {
        const HEARS: &str = "crates/a/tests/it/hears.rs";
        const DIAL: &str = "crates/a/tests/it/dial.rs";
        const ALONE: &str = "crates/a/tests/alone.rs";
        const PRODUCT: &str = "crates/b/src/lib.rs";
        const INLINE: &str = "crates/b/src/lib.rs::tests";
        let tree = |dial: &'static str| {
            Corpus::in_memory([
                ("crates/a/Cargo.toml", "[package]\n"),
                ("crates/b/Cargo.toml", "[package]\n"),
                ("crates/a/tests/it/main.rs", "mod dial;\nmod hears;\n"),
                (DIAL, dial),
                (
                    HEARS,
                    "use super::dial::dial;\n\nfn t() {\n    dial();\n}\n",
                ),
                (ALONE, "fn t() {\n    std::thread::spawn(f);\n}\n"),
                (PRODUCT, "#[cfg(test)]\nmod tests {\n    fn t() {}\n}\n"),
            ])
        };
        let before = tree("pub fn dial() {\n    std::net::UdpSocket::bind;\n}\n");
        let after = tree("pub fn dial() {}\n");
        let alone = Reached::of(&after, &mut Held::default()).expect("read alone");

        let mut held = Held::default();
        let first = Reached::of(&before, &mut held).expect("the first tree");
        assert_eq!(first.reach[HEARS], ["socket"]);
        let (files, modules, targets) = (
            held.files.clone(),
            held.modules.clone(),
            held.targets.clone(),
        );
        let second = Reached::of(&after, &mut held).expect("the second tree");
        assert_eq!(second.reach, alone.reach);
        assert!(second.reach[HEARS].is_empty());

        for path in [HEARS, ALONE, PRODUCT] {
            assert!(Arc::ptr_eq(&files[path], &held.files[path]), "{path}");
        }
        for path in [HEARS, ALONE, INLINE] {
            assert!(Arc::ptr_eq(&modules[path], &held.modules[path]), "{path}");
        }
        assert!(Arc::ptr_eq(&targets[ALONE], &held.targets[ALONE]));
        assert!(!Arc::ptr_eq(&files[DIAL], &held.files[DIAL]));
        assert!(!Arc::ptr_eq(&modules[DIAL], &held.modules[DIAL]));
        let root = "crates/a/tests/it/main.rs";
        assert!(!Arc::ptr_eq(&targets[root], &held.targets[root]));
    }

    /// Red when another run is told of a module or a target what a reading of it does not give, or
    /// reads again one whose texts stand.
    #[test]
    fn deterministic_test_layer_tells_a_run_what_another_read() {
        const DIAL: &str = "crates/a/tests/it/dial.rs";
        const HEARS: &str = "crates/a/tests/it/hears.rs";
        const ALONE: &str = "crates/a/tests/alone.rs";
        let tree = |dial: &'static str| {
            Corpus::in_memory([
                ("crates/a/Cargo.toml", "[package]\n"),
                ("crates/a/tests/it/main.rs", "mod dial;\nmod hears;\n"),
                (DIAL, dial),
                (
                    HEARS,
                    "use super::dial::dial;\n\nfn t() {\n    dial();\n}\n",
                ),
                (ALONE, "fn t() {\n    std::thread::spawn(f);\n}\n"),
            ])
        };
        let socket = tree("pub fn dial() {\n    std::net::UdpSocket::bind;\n}\n");
        let quiet = tree("pub fn dial() {}\n");
        let dir = wz_corpus::scratch::TempDir::new("wz-test-layer-").expect("a directory");
        let kept = crate::counts::OfFiles::at(dir.path.clone());
        let anew = || Held {
            parts: kept.parts("g"),
            ..Held::default()
        };
        // Whether a run read the module's items, and what its own text reaches.
        let read = |held: &Held, path: &str| {
            let module = &held.modules[path];
            (module.items.get().is_some(), module.own.get().is_some())
        };
        for (corpus, hears) in [(&socket, &["socket"][..]), (&quiet, &[])] {
            let fresh = Reached::of(corpus, &mut Held::default()).expect("read alone");
            assert_eq!(fresh.reach[HEARS], hears);
            let made = Reached::of(corpus, &mut anew()).expect("read and kept");
            assert_eq!(made.reach, fresh.reach);
            let mut held = anew();
            let told = Reached::of(corpus, &mut held).expect("told");
            assert_eq!(told.reach, fresh.reach);
            for path in [DIAL, HEARS, ALONE] {
                assert_eq!(read(&held, path), (false, false), "{path}");
            }
        }
        let mut held = anew();
        let moved = tree("pub fn dial() {\n    std::process::Command::new;\n}\n");
        let moved = Reached::of(&moved, &mut held).expect("one module moved");
        assert_eq!(moved.reach[HEARS], ["process"]);
        assert_eq!(read(&held, DIAL), (true, true));
        assert_eq!(read(&held, HEARS), (true, false));
        assert_eq!(read(&held, ALONE), (false, false));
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
             (--check | --selftest | --owed)\n                                               \
             [--base BASE]\n\
             wz-verify deterministic_test_layer_gate: error: one of the arguments --check --selftest --owed is required\n"
        );
        let both = GATE.main(&cx, &["--check".to_string(), "--owed".to_string()]);
        assert!(both
            .stderr
            .ends_with("error: argument --owed: not allowed with argument --check\n"));
        let help = GATE.main(&cx, &["-h".to_string()]);
        assert_eq!(help.code, 0);
        assert!(help
            .stdout
            .contains("\n  --owed       print each module outside"));
        assert!(help.stdout.contains("\nR4730 (no register item) -- a unit test module reaches no wall clock, no host\nsocket, no\n"));
    }
}
