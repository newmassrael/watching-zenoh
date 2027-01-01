// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `limit-read`: a table reads its limit from the snapshot its creator hands it, never from the
//! build, except to size its storage.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh limit_read_gate`. It is
//! the port of the script of the same name, whose output it gave byte for byte; that script is
//! deleted, and the rule is this file's. `tools/wz-verify/README.md` lists where the script's
//! reader of the tree and this one disagree.
//!
//! # The rule
//!
//! A table reads its limit from the snapshot its creator hands it (`SessionLimits`,
//! `RuntimeLimits`), never from the build, except to size its storage. A read of the build's
//! constant `caps::<LIMIT>` other than a const-generic argument or an array length is a finding,
//! unless the site is in `ALLOWED` with its reason or the limit is declared read from the build
//! (`read = "build"` in `deploy/wz-config.toml`). The declaration and `ALLOWED` are held to the
//! code both ways, so both shrink with it.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::LazyLock;

use regex::Regex;
use wz_corpus::{is_integration_test, Corpus, Literals, SourceFile};

use crate::decl::{declared_pending, limit_rows, LimitRow, DECL};
use crate::gate::{
    list_findings, list_holds, Arg, Cli, Context, Found, Gate, Moved, Origin, Reads, Report, Site,
    SiteKey,
};
use crate::text::{captures_not_after, is_word, py_list, py_str, py_str_list, py_tuple};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &["crates", "deploy/wz-config.toml"],
    env: &[],
    outside: &[],
};

/// The generated module, relative to the root: every limit with a snapshot field.
pub const GENERATED: &str = "crates/wz-session-core/src/limits_generated.rs";

/// The definitions of the build's values, which the gate does not read.
pub const DEFINITIONS: &[&str] = &[
    GENERATED,
    "crates/wz-session-core/src/caps.rs",
    "crates/wz-session-core/src/caps_generated.rs",
    "crates/wz-session-core/src/caps_binding_generated.rs",
];

pub const NOT_MOVED: &str =
    "no machine reads its snapshot field yet; its readers move to the snapshot bound by bound";

/// A read of a moved limit that may stay a read of the build. One line per allowed site.
pub const ALLOWED: &[Site] = &[
    Site::new(
        "crates/wz-session-core/src/filter_verdicts.rs",
        "HAS_FAR",
        "a constant that sizes the storage of the filters' words, near or apart, from the build's rows of each kind of filter; the session's limits hold the filters it admits to fewer",
    ),
    Site::new(
        "crates/wz-session-core/src/pubsub.rs",
        "_",
        "a build-time assertion on the storage the constant sizes: a fixed table's rows fit the u16 positions of the match cache",
    ),
    Site::new(
        "crates/wz-capi-coop/src/engine/plan.rs",
        "_",
        "a build-time assertion on the storage the constant sizes: the plan room's slots, each one bit of the room's u64 word of free slots",
    ),
    Site::new(
        "crates/wz-capi-coop/src/tls/mbedtls.rs",
        "HOST_ROOM",
        "the size of the one TLS arena of a process, a storage every session of it shares and which is reserved once, whatever each session's own limits lower",
    ),
    Site::new(
        "crates/wz-session-core/src/reply_stage.rs",
        "payload_most",
        "the payload a reply is admitted with on a policy that enforces its capacity: what that policy holds a reply in (a held reply's row, a batch it is encoded into) is sized for the build's MAX_REPLY_PAYLOAD_BYTES, so it keeps the build's value beside the stated one where the profile grows and a statement could raise the bound past it",
    ),
    Site::new(
        "crates/wz-runtime-coop/src/session_drive.rs",
        "_",
        "a build-time assertion on the storage the constant sizes: the cooperative engine's locator text holds every IPv4 locator",
    ),
    Site::new(
        "crates/wz-session-mcu/src/connect_manager.rs",
        "new",
        "a compile-time check of the endpoints a fixed image names against the endpoint and locator rows the build sizes; the fixed connect manager holds no snapshot",
    ),
    Site::new(
        "crates/wz-capi-coop/src/arena.rs",
        "MAX_FACE_SETS",
        "a constant that sizes the registry's table of face table sets from the build's faces and task cells; a session's limits hold the faces it admits to fewer through ArenaPlan::of",
    ),
    Site::new(
        "crates/wz-capi-coop/src/engine/registry/placed.rs",
        "FIRST_KEY",
        "a constant that parts the page past an arena between its rows and its keys, room the build lays out for one key of its longest; a session's limits hold the keys it admits to shorter ones",
    ),
    Site::new(
        "crates/wz-capi-pico/src/process_pool.rs",
        "BUILT_TOKENS",
        "a constant that sizes the process's pool of cancellation tokens from the gets each session's tables hold at most, as TOKEN_PLACES sizes a kernel's table; the pool is reserved for the process, apart from any session's limits",
    ),
    Site::new(
        "crates/wz-capi-pico/src/session.rs",
        "OPEN_DIALS",
        "a constant that sizes the rows a region the build lays out holds the endpoints a session dials in, and the list an open reads them into; a session that dials more than its limits allow is refused at its open by that limit",
    ),
    Site::new(
        "crates/wz-session-core/src/link_settings.rs",
        "state_path",
        "the refusal of a delivery path whose dispatch lane states more events than a lane holds, a lane being storage the constant sizes (each runtime's lane of the build's events); a statement may ask fewer, never more",
    ),
    Site::new(
        "crates/wz-session-core/src/session_init_params.rs",
        "WAIT_BEFORE_DROP_US",
        "the wait of a queue configuration no session is there to state (TxQueueConf::upstream), the default of a zenoh node's file; a session's queue has the wait of its own limits through TxQueueConf::of_snapshot",
    ),
    Site::new(
        "crates/wz-session-core/src/session_init_params.rs",
        "WAIT_BEFORE_CLOSE_US",
        "the wait of a link's writer until a session hands the link its own (TxPipeline::DEFAULT), and of a queue configuration no session is there to state; a session's queue has the wait of its own limits through TxQueueConf::of_snapshot",
    ),
    Site::new(
        "crates/wz-capi-pico/src/process_pool.rs",
        "LARGEST_MESSAGE",
        "a constant that sizes the blocks of the process's payload pools by the largest message the build's batches and rejoining hold; the pools are reserved once for the process, apart from any session's limits",
    ),
    Site::new(
        "crates/wz-capi-pico/src/process_pool.rs",
        "LARGEST_BLOCK",
        "a constant that sizes the largest block of the process's payload pools by the build's longest key beside its largest message; the pools are reserved once for the process, apart from any session's limits",
    ),
    Site::new(
        "crates/wz-capi-port/src/cancellation.rs",
        "TOKEN_PLACES",
        "a constant that sizes the process's places for cancellation tokens from the build's engine rows and the gets each session's tables hold at most; the places are reserved for the process, apart from any session's limits",
    ),
    Site::new(
        "crates/wz-session-core/src/reply_hold.rs",
        "_",
        "a build-time assertion on the storage the constant sizes: a held row is linked by its place counted from one, in a u16",
    ),
    Site::new(
        "crates/wz-session-core/src/reply_hold.rs",
        "MOST_ROWS",
        "a constant that sizes the rows a hold lays out past its table and their runs, and the build's bound under which a hold keeps its session's as a gap, so zero is the build's; the bound itself is what the session's limits state (HeldReplies::limit_to)",
    ),
    Site::new(
        "crates/wz-session-core/src/process_limits.rs",
        "e2e_sender_slots",
        "the limit of a build without the capability that reads it (`e2e-sender-demux`): no runtime row exists then, so the build's E2E_SENDER_SLOTS is the bound every reader of the row takes",
    ),
    Site::new(
        "crates/wz-session-core/src/process_limits.rs",
        "instance_key_fields",
        "the limit of a build without the capability that reads it (`instance-key`): no runtime row exists then, so the build's INSTANCE_KEY_FIELDS is the bound every reader of the row takes",
    ),
    Site::new(
        "crates/wz-session-core/src/process_limits.rs",
        "instances_per_message",
        "the limit of a build without the capability that reads it (`instance-key`): no runtime row exists then, so the build's INSTANCES_PER_MESSAGE is the bound every reader of the row takes",
    ),
    Site::new(
        "crates/wz-runtime-coop/src/faces.rs",
        "write",
        "the refusal of an endpoint's text longer than the row it is written into, a row being storage the constant sizes (MAX_LOCATOR_LEN); an open judges the text before any session holds a snapshot",
    ),
    Site::new(
        "crates/wz-session-core/src/face_listener_rows.rs",
        "<module>",
        "the import of the constants that size the rows of the transport and link events listeners (ROWS), storage laid out once for the build",
    ),
    Site::new(
        "crates/wz-session-core/src/link_restriction.rs",
        "_",
        "the check that a build whose sets name links holds no more connect rows, ports or groups than each kind has link slots, which stops the build as it compiles",
    ),
    Site::new(
        "crates/wz-session-core/src/endpoint_tries.rs",
        "HELD",
        "a constant that sizes the record of a session's endpoints (EndpointTries), a row for each the build holds, storage laid out once for the build",
    ),
    Site::new(
        "crates/wz-capi-pico/src/session_groups.rs",
        "GROUP_ROWS",
        "how many group rows a layer of a config holds, written before any session of it has limits; the open judges the count against the session's",
    ),
    Site::new(
        "crates/wz-capi-coop/src/engine/parked.rs",
        "BATCH",
        "a constant that sizes the store the session's reader keeps the Requests of a link that owes answers in (KEPT_BYTES), and the share of it past which a read stops: one batch of the build's PICO_UNICAST_BATCH_BYTES, which a frame of Requests read from one link never passes; the store is one for the session, apart from any link's limits",
    ),
    Site::new(
        "crates/wz-capi-coop/src/engine/parked.rs",
        "KEY_MOST",
        "a constant that sizes the room a read takes in that store for the key of a Request it has not read yet, which no session's bound of its own keys says the length of: four of the build's longest where a peer's runs longer, a longer one taking more as it is kept (Room::keep)",
    ),
    Site::new(
        "crates/wz-capi-coop/src/engine/parked.rs",
        "REQUEST_MOST",
        "a constant that sizes the room the store of kept Requests keeps past its batch (KEPT_BYTES) for the one Request a read hands before it is asked again: its head, the build's longest key (MAX_KEYEXPR_BYTES) and its longest message (MESSAGE_MOST)",
    ),
    Site::new(
        "crates/wz-capi-coop/src/engine/parked.rs",
        "MESSAGE_MOST",
        "the longest message that room is sized for: a batch, or one rejoined from the build's PICO_FRAG_MAX_BYTES; a longer one is left in its stream (too_long), so no session's limits are read here",
    ),
    Site::new(
        "crates/wz-session-core/src/shared_key_ids.rs",
        "block",
        "the most rows a dictionary reserves before its entries are read, so that a text that only seems a list takes no more; a document is read before any session, and a session that holds fewer refuses the dictionary at its open",
    ),
    Site::new(
        "crates/wz-session-core/src/shared_key_ids/block.rs",
        "PLACE_BYTES",
        "a constant that sizes the one place a library lays out for a dictionary's block, by the most entries the build lets a session hold; the place is one for the process, and a session that holds fewer refuses a longer dictionary at its open",
    ),
    Site::new(
        "crates/wz-session-core/src/row_pool.rs",
        "INDEXES",
        "a constant that leaves the tree of a long table out of a build in which no peer holds more rows than a walk is cheap over; a session's bound is the build's or less, and whether one table hangs its rows is read from that table's own count",
    ),
    Site::new(
        "crates/wz-session-core/src/row_pool.rs",
        "SHARES",
        "a constant that leaves the count of the rows a pool's tables share out of a build in which no peer holds more rows than the pool keeps for each table; a session's bound is the build's or less, and whether one table takes a shared row is read from that table's own count",
    ),
    Site::new(
        "crates/wz-session-core/src/face.rs",
        "LINK_LOCATOR_BYTES",
        "a constant that sizes the text a link's snapshot and row hold a locator in: the build's longest locator, the longest endpoint of a group and the longest IP end",
    ),
    Site::new(
        "crates/wz-session-core/src/locator.rs",
        "parse_any_locator",
        "the refusal of a locator longer than the text a link's snapshot holds it in (LINK_LOCATOR_BYTES), which is the build's; a parse is made before any session, and holds no snapshot",
    ),
    Site::new(
        "crates/wz-session-core/src/locator.rs",
        "fmt",
        "the words of that refusal, which state the bound it was made under",
    ),
    Site::new(
        "crates/wz-session-core/src/transport_refusal.rs",
        "fmt",
        "the words of the refusal of an endpoint's text longer than the build's storage of one, which state that bound",
    ),
    Site::new(
        "crates/wz-session-core/src/session_tables.rs",
        "BUILD",
        "the build's bound of each table, under which a table keeps its own bound as a gap, so zero is the build's; the bound itself is what the session's limits resolve under it, which the creator hands the tables",
    ),
    Site::new(
        "crates/wz-session-core/src/session_tables/told.rs",
        "KEYEXPR_PLACE_WORDS",
        "a constant that sizes the words of a set of a table's rows, one bit a row of the build's declared key expressions; a session's limits hold the rows it admits to fewer",
    ),
    Site::new(
        "crates/wz-session-core/src/session_tables/told.rs",
        "ROW_FACES",
        "the size of a row's told set, one bit for each place of the build's face table, those of its groups among them: the bits lie in the row itself, whose size the build fixes; a session's limits hold the faces it admits to fewer",
    ),
];

/// A site that reads a snapshot it built itself from another statement than its creator's, so
/// its read moves no limit. One line per site.
pub const OWN_SNAPSHOTS: &[Site] = &[];

/// Each limit's name, as the generated module declares it.
static LIMIT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"const LIMIT: &'static str = "([A-Z][A-Z0-9_]*)";"#).expect("a valid pattern")
});
/// A path that ends in `caps::<NAME>`, refused after a word character.
static READ_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"caps\s*::\s*(?P<name>[A-Z][A-Z0-9_]*)\b").expect("a valid pattern")
});
/// A `use` group under `caps`: `caps::{A, B as C, ..}`, refused after a word character.
static GROUP_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"caps\s*::\s*\{(?P<body>[^{}]*)\}").expect("a valid pattern"));
static NAME_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b[A-Z][A-Z0-9_]*\b").expect("a valid pattern"));
/// A call of a snapshot's accessor: `.<field>()` or `.<field>_held()`.
static ACCESSOR_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\.\s*(?P<field>[a-z][a-z0-9_]*?)(?:_held)?\s*\(\s*\)").expect("a valid pattern")
});

/// The gate.
pub struct LimitRead;

/// A read of a limit's build value in production code, storage left out.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Read {
    pub path: String,
    pub line: usize,
    pub item: String,
    pub name: String,
}

fn fail(error: impl std::fmt::Display) -> String {
    format!("limit-read FAIL: {error}")
}

/// Every limit with a snapshot field, as the generated module declares it.
fn limits(corpus: &Corpus) -> Result<BTreeSet<String>, String> {
    let Some(file) = corpus.file(GENERATED) else {
        return Err(format!(
            "limit-read FAIL: {GENERATED} is not there; the gate has no limit to read"
        ));
    };
    let names: BTreeSet<String> = LIMIT_RE
        .captures_iter(file.text().map_err(fail)?)
        .map(|caps| caps[1].to_string())
        .collect();
    if names.is_empty() {
        return Err(format!("limit-read FAIL: {GENERATED} declares no limit"));
    }
    Ok(names)
}

fn is_opener(b: u8) -> bool {
    matches!(b, b'(' | b'[' | b'{')
}

fn is_closer(b: u8) -> bool {
    matches!(b, b')' | b']' | b'}')
}

/// The offset of the innermost `(`, `[` or `{` open at `pos`.
fn innermost_open(text: &[u8], pos: usize) -> Option<usize> {
    let mut stack = Vec::new();
    for (i, &b) in text[..pos].iter().enumerate() {
        if is_opener(b) {
            stack.push(i);
        } else if is_closer(b) {
            stack.pop();
        }
    }
    stack.last().copied()
}

/// The character before byte `i` (a character boundary), a space at the start.
fn char_before(text: &str, i: usize) -> char {
    text[..i].chars().next_back().unwrap_or(' ')
}

/// Whether the `{` at `brace` is an argument of a generic list: back from it, at its own
/// bracket depth, an unclosed `<` comes before the bracket or statement that holds it.
///
/// A generic list's brackets are told from the comparison operators by their spacing, which
/// `cargo fmt --check` holds every crate to: a list's `<` follows a name or `::` with no space
/// and its `>` follows no space, while an operator stands between spaces. A qualified path opens
/// a list straight after the first or as a later argument: its `<` follows a `<` or a space and
/// comes before a name.
fn in_generic_list(text: &str, brace: usize) -> bool {
    let bytes = text.as_bytes();
    let mut depth = 0i64;
    let mut angle = 0i64;
    let mut i = brace;
    while i > 0 {
        i -= 1;
        let ch = bytes[i];
        if is_closer(ch) {
            depth += 1;
        } else if is_opener(ch) {
            if depth == 0 {
                return false;
            }
            depth -= 1;
        } else if depth == 0 {
            if ch == b';' {
                return false;
            }
            if ch == b'>' {
                let prev = char_before(text, i);
                if !prev.is_whitespace() && !"-=>".contains(prev) {
                    angle += 1;
                }
            } else if ch == b'<' {
                let prev = char_before(text, i);
                let opens = prev.is_alphanumeric()
                    || prev == '_'
                    || prev == ':'
                    || ((prev == '<' || prev.is_whitespace()) && opens_a_name(text, i + 1));
                if opens {
                    if angle == 0 {
                        return true;
                    }
                    angle -= 1;
                }
            }
        }
    }
    false
}

/// Whether a name starts at `at` after a run of `<`: the run a nested qualified path opens
/// with, told from a shift (`n << 2`), whose run a space follows.
fn opens_a_name(text: &str, mut at: usize) -> bool {
    while text.as_bytes().get(at) == Some(&b'<') {
        at += 1;
    }
    text[at..]
        .chars()
        .next()
        .is_some_and(|c| c.is_alphanumeric() || c == '_')
}

fn has_top_level_semicolon(text: &[u8], start: usize, end: usize) -> bool {
    let mut depth = 0i64;
    for &b in &text[start..end] {
        if is_opener(b) {
            depth += 1;
        } else if is_closer(b) {
            depth -= 1;
        } else if b == b';' && depth == 0 {
            return true;
        }
    }
    false
}

/// Whether the read at `pos` sizes storage: an array's length or a const-generic argument.
fn is_storage(text: &str, pos: usize) -> bool {
    let bytes = text.as_bytes();
    let Some(open) = innermost_open(bytes, pos) else {
        return false;
    };
    match bytes[open] {
        b'[' => has_top_level_semicolon(bytes, open + 1, pos),
        b'{' => {
            if in_generic_list(text, open) {
                return true;
            }
            innermost_open(bytes, open).is_some_and(|outer| {
                bytes[outer] == b'[' && has_top_level_semicolon(bytes, outer + 1, open)
            })
        }
        _ => false,
    }
}

/// Whether `path` under `crates/` may be a production source: neither a definition nor an
/// integration test.
fn may_be_production(path: &str) -> bool {
    !DEFINITIONS.contains(&path) && !is_integration_test(path)
}

/// Whether a change of `path` may add a read of the build.
fn is_subject(path: &str) -> bool {
    path.starts_with("crates/") && path.ends_with(".rs") && may_be_production(path)
}

/// Every production source: under `crates/`, minus the definitions, the integration tests and
/// the files only a test build compiles, in the corpus's order.
fn production(corpus: &Corpus) -> Result<Vec<&SourceFile>, String> {
    let test_only = corpus.test_only_files("crates").map_err(fail)?;
    Ok(corpus
        .rust_sources("crates")
        .into_iter()
        .filter(|f| may_be_production(f.path()) && !test_only.contains(f.path()))
        .collect())
}

fn file_reads(file: &SourceFile, names: &BTreeSet<String>) -> Result<Vec<Read>, wz_corpus::Error> {
    let stripped = file.stripped(Literals::Blank)?;
    if !stripped.contains("caps") {
        return Ok(Vec::new());
    }
    let mut hits: Vec<(usize, String)> = captures_not_after(&READ_RE, stripped, |_| true, is_word)
        .iter()
        .filter(|caps| names.contains(&caps["name"]))
        .map(|caps| {
            (
                caps.get(0).expect("group 0").start(),
                caps["name"].to_string(),
            )
        })
        .collect();
    for group in captures_not_after(&GROUP_RE, stripped, |_| true, is_word) {
        let body = group.name("body").expect("the group has a body");
        for name in NAME_RE.find_iter(body.as_str()) {
            if names.contains(name.as_str()) {
                hits.push((body.start() + name.start(), name.as_str().to_string()));
            }
        }
    }
    if hits.is_empty() {
        return Ok(Vec::new());
    }
    let syntax = file.syntax()?;
    let mut found = Vec::new();
    for (at, name) in hits {
        if syntax.in_test(at) || is_storage(stripped, at) {
            continue;
        }
        found.push(Read {
            path: file.path().to_string(),
            line: file.line_of(at)?,
            item: enclosing(syntax, at),
            name,
        });
    }
    Ok(found)
}

fn enclosing(syntax: &wz_corpus::Syntax, at: usize) -> String {
    syntax
        .enclosing_item(at)
        .map_or_else(|| "<module>".to_string(), |item| item.name.clone())
}

fn reads_in(
    corpus: &Corpus,
    production: &[&SourceFile],
    names: &BTreeSet<String>,
) -> Result<Vec<Read>, String> {
    let mut found: Vec<Read> = corpus
        .par_map(production, |file| file_reads(file, names))
        .into_iter()
        .collect::<Result<Vec<_>, _>>()
        .map_err(fail)?
        .into_iter()
        .flatten()
        .collect();
    found.sort();
    Ok(found)
}

/// Every read of a limit's build value in production code, storage left out, sorted.
pub fn reads(corpus: &Corpus) -> Result<Vec<Read>, String> {
    let names = limits(corpus)?;
    reads_in(corpus, &production(corpus)?, &names)
}

/// Each limit whose snapshot field production code reads, with the first site (`path:line`):
/// the field is the limit's name in lower case, read through its accessor. A read at a site
/// `own` lists reads a snapshot of the site's own and is left out; the second value is the
/// listed sites a read was found at.
fn snapshot_reads(
    corpus: &Corpus,
    production: &[&SourceFile],
    names: &BTreeSet<String>,
    own: &[Site],
) -> Result<(BTreeMap<String, String>, HashSet<SiteKey>), String> {
    let fields: BTreeMap<String, &String> = names
        .iter()
        .map(|name| (name.to_lowercase(), name))
        .collect();
    let accessors = corpus
        .par_map(production, |file| {
            let stripped = file.stripped(Literals::Blank)?;
            Ok::<_, wz_corpus::Error>(
                ACCESSOR_RE
                    .captures_iter(stripped)
                    .filter_map(|caps| {
                        let name = fields.get(&caps["field"])?;
                        Some((caps.get(0).expect("group 0").start(), (*name).clone()))
                    })
                    .collect::<Vec<_>>(),
            )
        })
        .into_iter()
        .collect::<Result<Vec<_>, _>>()
        .map_err(fail)?;
    let mut found = BTreeMap::new();
    let mut used = HashSet::new();
    for (file, hits) in production.iter().zip(accessors) {
        if hits.is_empty() {
            continue;
        }
        let syntax = file.syntax().map_err(fail)?;
        for (at, name) in hits {
            if syntax.in_test(at) {
                continue;
            }
            let item = enclosing(syntax, at);
            if let Some(site) = own.iter().find(|site| site.allows(file.path(), &item)) {
                used.insert(site.key());
                continue;
            }
            if let Entry::Vacant(first) = found.entry(name) {
                let line = file.line_of(at).map_err(fail)?;
                first.insert(format!("{}:{line}", file.path()));
            }
        }
    }
    Ok((found, used))
}

/// The reads of `found` no site of `allowed` lists, those of a limit of `pending` left out, and
/// the sites a read was found at.
fn unlisted(
    found: &[Read],
    pending: &BTreeMap<String, String>,
    allowed: &[Site],
) -> (Vec<Found>, HashSet<SiteKey>) {
    let mut findings = Vec::new();
    let mut used = HashSet::new();
    for read in found {
        if pending.contains_key(&read.name) {
            continue;
        }
        match allowed
            .iter()
            .find(|site| site.allows(&read.path, &read.item))
        {
            None => findings.push(Found {
                key: format!("{}: {} in {}", read.path, read.name, read.item),
                text: format!(
                    "{}:{} reads the build's {} in `{}`; a table reads the snapshot its creator \
                     hands it (`SessionLimits` / `RuntimeLimits`) and the build only to size \
                     storage. Take the limit from the creator, or list the site in ALLOWED with \
                     the reason it may read the build",
                    read.path, read.line, read.name, read.item
                ),
            }),
            Some(site) => {
                used.insert(site.key());
            }
        }
    }
    (findings, used)
}

/// The finding of a listed site at which nothing is read.
fn stale(site: &Site) -> String {
    format!(
        "the allowed site {} :: {} reads the build no longer; take it off ALLOWED",
        site.pattern, site.item
    )
}

/// What the sources of `files` that `moved` names read of the build, and the listed sites of those
/// paths at which nothing is read. What only the whole tree says is Layer C0's: a limit no machine
/// reads from the snapshot, and one that is declared read from the build and is not.
fn changed(
    corpus: &Corpus,
    files: &[&SourceFile],
    moved: &Moved,
    pending: impl FnOnce() -> Result<BTreeMap<String, String>, String>,
    allowed: &[Site],
) -> Result<Vec<Found>, String> {
    let mut reading = Vec::new();
    for file in files {
        if moved.paths.contains(file.path()) && file.text().map_err(fail)?.contains("caps") {
            reading.push(*file);
        }
    }
    let (mut findings, used) = if reading.is_empty() {
        (Vec::new(), HashSet::new())
    } else {
        let found = reads_in(corpus, &reading, &limits(corpus)?)?;
        unlisted(&found, &pending()?, allowed)
    };
    for site in allowed {
        if site.is_exact() && moved.paths.contains(site.pattern) && !used.contains(&site.key()) {
            let text = stale(site);
            findings.push(Found {
                key: text.clone(),
                text,
            });
        }
    }
    Ok(findings)
}

/// The findings over `corpus` against `pending` (the limits declared read from the build, each
/// with its reason), `allowed` and `own`, and how many reads were found.
pub fn check(
    corpus: &Corpus,
    pending: &BTreeMap<String, String>,
    allowed: &[Site],
    own: &[Site],
) -> Result<(Vec<String>, usize), String> {
    let mut findings = Vec::new();
    let known = limits(corpus)?;
    for (name, reason) in pending {
        if !known.contains(name) {
            findings.push(format!(
                "the declaration says {name} is read from the build, and {GENERATED} gives it \
                 no snapshot field; regenerate it (`wz_config.py --write`)"
            ));
        }
        if reason.trim().is_empty() {
            findings.push(format!("the pending limit {name} states no reason"));
        }
    }
    findings.extend(list_findings("allowed", allowed));
    findings.extend(list_findings("own-snapshot", own));
    let production = production(corpus)?;
    let found = reads_in(corpus, &production, &known)?;
    let (outside, used) = unlisted(&found, pending, allowed);
    findings.extend(outside.into_iter().map(|one| one.text));
    let (moved, own_used) = snapshot_reads(corpus, &production, &known, own)?;
    for (name, reason) in pending {
        if let Some(site) = moved.get(name) {
            findings.push(format!(
                "the limit {name} is declared `read = \"build\"` ({reason}), and production \
                 code reads it from the snapshot ({site}); its readers have moved, so declare it \
                 `read = \"snapshot\"` in {DECL} and the gate holds its every read"
            ));
        }
    }
    for name in &known {
        if !pending.contains_key(name) && !moved.contains_key(name) {
            let field = name.to_lowercase();
            findings.push(format!(
                "no machine reads the snapshot field of {name} (`.{field}()` or \
                 `.{field}_held()`), so its readers have not moved; declare it \
                 `read = \"build\"` in {DECL}"
            ));
        }
    }
    for site in allowed {
        if site.is_exact() && !used.contains(&site.key()) {
            findings.push(stale(site));
        }
    }
    for site in own {
        if site.is_exact() && !own_used.contains(&site.key()) {
            findings.push(format!(
                "the own-snapshot site {} :: {} reads no snapshot field; take it off \
                 OWN_SNAPSHOTS",
                site.pattern, site.item
            ));
        }
    }
    Ok((findings, found.len()))
}

/// The limits the tree declares read from the build.
fn tree_pending(corpus: &Corpus) -> Result<BTreeMap<String, String>, String> {
    declared_pending(&tree_rows(corpus)?, NOT_MOVED).map_err(|e| fail(format!("{DECL}: {e}")))
}

/// The declaration's rows, read from the tree.
fn tree_rows(corpus: &Corpus) -> Result<Vec<LimitRow>, String> {
    let file = corpus
        .file(DECL)
        .ok_or_else(|| fail(format!("{DECL} is not there")))?;
    limit_rows(file.text().map_err(fail)?).map_err(|e| fail(format!("{DECL}: {e}")))
}

/// The script's argparse, its strings as `main` gives them.
const CLI: Cli = Cli {
    description: Some(
        "R4557 (no register item) -- a table reads its limit from the snapshot its \
         creator hands it,",
    ),
    args: &[
        Arg::flag(&["--check"], "check")
            .help("hold the crates to the declaration, ALLOWED and OWN_SNAPSHOTS"),
        Arg::flag(&["--selftest"], "selftest").help("drive every rule over a fixture tree"),
        Arg::optional(&["--list"], "list", Some(""))
            .metavar("LIMIT")
            .help("print every read outside storage, of LIMIT or of every limit"),
    ],
    groups: &[],
    epilog: None,
    add_help: true,
    raw_description: false,
};

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &LimitRead;

impl Gate for LimitRead {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify limit_read_gate")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn lists(&self) -> bool {
        true
    }

    fn cli(&self) -> Cli {
        CLI
    }

    /// A screen: whether a source is compiled by a test build alone takes the modules of every
    /// crate to say.
    fn change(&self, tree: &Corpus, moved: &Moved) -> Option<Result<Vec<Found>, String>> {
        if !moved.paths.iter().any(|path| is_subject(path)) {
            return None;
        }
        let files: Vec<&SourceFile> = tree
            .rust_sources("crates")
            .into_iter()
            .filter(|file| may_be_production(file.path()))
            .collect();
        Some(changed(tree, &files, moved, || tree_pending(tree), ALLOWED))
    }

    fn change_whole(&self, tree: &Corpus, moved: &Moved) -> Option<Result<Vec<Found>, String>> {
        Some(
            production(tree)
                .and_then(|files| changed(tree, &files, moved, || tree_pending(tree), ALLOWED)),
        )
    }

    fn check(&self, cx: &Context) -> Report {
        let result = cx.corpus().map_err(fail).and_then(|corpus| {
            let pending = tree_pending(corpus)?;
            let (findings, count) = check(corpus, &pending, ALLOWED, OWN_SNAPSHOTS)?;
            Ok((findings, count, limits(corpus)?.len(), pending.len()))
        });
        let (findings, count, known, pending) = match result {
            Ok(result) => result,
            Err(message) => return Report::refused(message),
        };
        let mut report = Report::default();
        if findings.is_empty() {
            let moved = known as i64 - pending as i64;
            report.out(format!(
                "  limit-read: {count} read(s) of the build outside storage; {moved} limit(s) \
                 read from the snapshot, {pending} declared read from the build ({NOT_MOVED}), \
                 {} allowed site(s), {} own-snapshot site(s)",
                ALLOWED.len(),
                OWN_SNAPSHOTS.len()
            ));
        } else {
            report.code = 1;
            report.err("limit-read FAIL:");
            for line in findings {
                report.err(format!("  - {line}"));
            }
        }
        report
    }

    fn list(&self, cx: &Context, which: &str) -> Report {
        let found = match cx.corpus().map_err(fail).and_then(reads) {
            Ok(found) => found,
            Err(message) => return Report::refused(message),
        };
        let mut report = Report::default();
        for read in found {
            if which.is_empty() || read.name == which {
                report.out(format!(
                    "{}:{}: {} in `{}`",
                    read.path, read.line, read.name, read.item
                ));
            }
        }
        report
    }

    fn selftest(&self, cx: &Context) -> Report {
        let fixture = fixture();
        let mut failures: Vec<String> = CASES.iter().flat_map(|(_, case)| case(&fixture)).collect();
        failures.extend(case_declared_pending());
        // The real lists: each limit declared read from the build is a limit, and each listed
        // site names a file.
        match cx.corpus() {
            Ok(corpus) => {
                match limits(corpus).and_then(|known| {
                    let pending = declared_pending(&tree_rows(corpus)?, NOT_MOVED)
                        .map_err(|e| fail(format!("{DECL}: {e}")))?;
                    Ok((known, pending))
                }) {
                    Ok((known, pending)) => {
                        for name in pending.keys().filter(|name| !known.contains(*name)) {
                            failures.push(format!(
                                "the declaration names {name}, which is no limit with a snapshot field"
                            ));
                        }
                    }
                    Err(message) => failures.push(message),
                }
                failures.extend(list_holds(corpus, "ALLOWED", ALLOWED));
                failures.extend(list_holds(corpus, "OWN_SNAPSHOTS", OWN_SNAPSHOTS));
            }
            Err(e) => failures.push(format!("the tree cannot be read: {e}")),
        }
        let mut report = Report::default();
        if failures.is_empty() {
            report.out("  limit-read: selftest OK");
        } else {
            report.code = 1;
            for line in failures {
                report.err(format!("  limit-read SELFTEST FAIL: {line}"));
            }
        }
        report
    }
}

/// The fixture tree every rule is driven over.
fn fixture() -> Corpus {
    Corpus::in_memory([
        (
            GENERATED,
            concat!(
                "impl LimitSpec for A { const LIMIT: &'static str = \"MOVED\"; }\n",
                "impl LimitSpec for B { const LIMIT: &'static str = \"WAITING\"; }\n",
                "impl LimitSpec for C { const LIMIT: &'static str = \"DONE\"; }\n",
                "const X: usize = caps::MOVED;\n",
            ),
        ),
        (
            "crates/wz-session-core/src/caps.rs",
            "pub const MOVED: usize = 4;\n",
        ),
        (
            "crates/a/src/lib.rs",
            concat!(
                "pub struct Table {\n    v: BoundedVec<u8, { caps::MOVED }, P>,\n",
                "    a: [u8; caps::MOVED],\n    b: [u8; { caps::DONE }],\n}\n",
                "pub type Keyed<P> =\n    Map<Row<<P as Store>::Key>, { caps::MOVED }, P>;\n",
                "pub type Lens<P> =\n    Map<Row<<P as Store>::Key, <P as Store>::Len>, { caps::MOVED }, P>;\n",
                "pub type Pinned<F> =\n    BoundedVec<\n        <<F as Rows>::Sub as Row>::Call,\n",
                "        { caps::MOVED },\n        Static,\n    >;\n",
                "pub fn shifted(n: usize) -> usize {\n    f(n << 2, { caps::MOVED })\n}\n",
                "pub fn turbo() -> usize {\n    Foo::<{ crate::caps::MOVED }>::new().len()\n}\n",
                "pub fn fill() -> [u8; 4] {\n    [0; caps::MOVED]\n}\n",
                "pub fn machine(n: usize) -> bool {\n    n < caps::MOVED\n}\n",
                "pub fn call(n: usize) -> usize {\n    f(n, { caps::MOVED })\n}\n",
                "pub fn indexed(v: &[u8]) -> u8 {\n    v[caps::MOVED - 1]\n}\n",
                "pub fn compared(n: usize) -> bool {\n    n < 2 && {\n        caps::MOVED > n\n    }\n}\n",
                "pub fn creator() -> usize {\n    wz_session_core::caps::MOVED\n}\n",
                "use crate::caps::{OTHER, MOVED as M};\n",
                "pub fn waiting() -> usize {\n    caps::WAITING\n}\n",
                "pub fn capacity() -> usize {\n    caps::OTHER\n}\n",
                "pub fn table(limits: &SessionLimits) -> Quota {\n    limits.moved_held()\n}\n",
                "pub fn parameter(limits: &SessionLimits) -> usize {\n    limits.done()\n}\n",
                "pub fn from_env(n: usize) -> usize {\n    let mut own = SessionLimits::defaults();\n",
                "    own.select_waiting(n);\n    own.waiting()\n}\n",
                "// limits.waiting() and caps::MOVED in a comment are prose.\n",
                "pub fn quoted() -> &'static str {\n    \"caps::MOVED\"\n}\n",
                "#[cfg(test)]\nmod tests {\n    fn t() { let _ = caps::MOVED; limits.waiting(); }\n}\n",
            ),
        ),
        (
            "crates/a/tests/it.rs",
            "fn t() { let _ = caps::MOVED; }\n",
        ),
    ])
}

type Case = fn(&Corpus) -> Vec<String>;

/// The selftest's fixture cases, in its order; each is a test of its own too.
const CASES: &[(&str, Case)] = &[
    ("reads", case_reads),
    ("pending", case_pending),
    ("moved", case_moved),
    ("unmoved", case_unmoved),
    ("unlisted own", case_unlisted_own),
    ("no limit", case_no_limit),
    ("stale", case_stale),
    ("stale own", case_stale_own),
    ("incomplete", case_incomplete),
];

const FIXTURE_ALLOWED: &[Site] = &[
    Site::new("crates/a/src/lib.rs", "creator", "a creator"),
    Site::new("crates/a/src/lib.rs", "<module>", "an import"),
    Site::new("crates/a/src/lib.rs", "call", "a call"),
    Site::new("crates/a/src/lib.rs", "shifted", "a shift"),
    Site::new("crates/a/src/lib.rs", "indexed", "an index"),
    Site::new("crates/a/src/lib.rs", "compared", "a block"),
];

const FIXTURE_OWN: &[Site] = &[Site::new(
    "crates/a/src/lib.rs",
    "from_env",
    "a snapshot of its own, read back",
)];

fn pending(extra: &[(&str, &str)]) -> BTreeMap<String, String> {
    let mut pending = BTreeMap::from([("WAITING".to_string(), "not moved".to_string())]);
    pending.extend(extra.iter().map(|(k, v)| (k.to_string(), v.to_string())));
    pending
}

fn findings_of(
    corpus: &Corpus,
    pending: &BTreeMap<String, String>,
    allowed: &[Site],
    own: &[Site],
) -> Result<Vec<String>, String> {
    check(corpus, pending, allowed, own).map(|(findings, _)| findings)
}

/// One failure, `message` and the findings, when `holds` is false.
fn expect(holds: bool, message: &str, findings: &[String]) -> Vec<String> {
    if holds {
        Vec::new()
    } else {
        vec![format!("{message}, got {}", py_str_list(findings))]
    }
}

/// Every read outside storage is found once, at its item.
fn case_reads(corpus: &Corpus) -> Vec<String> {
    let found = match reads(corpus) {
        Ok(found) => found,
        Err(message) => return vec![message],
    };
    let got: BTreeSet<(String, String, String)> = found
        .iter()
        .map(|r| (r.path.clone(), r.item.clone(), r.name.clone()))
        .collect();
    let want: BTreeSet<(String, String, String)> = [
        ("machine", "MOVED"),
        ("call", "MOVED"),
        ("shifted", "MOVED"),
        ("indexed", "MOVED"),
        ("compared", "MOVED"),
        ("creator", "MOVED"),
        ("<module>", "MOVED"),
        ("waiting", "WAITING"),
    ]
    .iter()
    .map(|(item, name)| {
        (
            "crates/a/src/lib.rs".to_string(),
            item.to_string(),
            name.to_string(),
        )
    })
    .collect();
    let mut failures = Vec::new();
    if got != want {
        let repr = |set: &BTreeSet<(String, String, String)>| {
            py_list(
                set.iter()
                    .map(|(p, i, n)| py_tuple(&[p.as_str(), i.as_str(), n.as_str()])),
            )
        };
        failures.push(format!("reads found {}, want {}", repr(&got), repr(&want)));
    }
    if found.len() != want.len() {
        failures.push(format!(
            "{} reads found, want {}: one each",
            found.len(),
            want.len()
        ));
    }
    failures
}

/// The one unlisted machine is refused, and a pending limit's read is allowed.
fn case_pending(corpus: &Corpus) -> Vec<String> {
    let findings = match findings_of(corpus, &pending(&[]), FIXTURE_ALLOWED, FIXTURE_OWN) {
        Ok(findings) => findings,
        Err(message) => return vec![message],
    };
    let refused: Vec<&String> = findings
        .iter()
        .filter(|f| f.contains("reads the build's"))
        .collect();
    let mut failures = expect(
        refused.len() == 1 && refused[0].contains("`machine`"),
        "the one unlisted machine is refused",
        &findings,
    );
    failures.extend(expect(
        findings.len() == 1,
        "a pending limit's read is allowed",
        &findings,
    ));
    failures
}

/// A pending limit whose snapshot field is read is stale.
fn case_moved(corpus: &Corpus) -> Vec<String> {
    let pending = pending(&[("DONE", "moved already")]);
    match findings_of(corpus, &pending, FIXTURE_ALLOWED, FIXTURE_OWN) {
        Ok(findings) => expect(
            findings
                .iter()
                .any(|f| f.contains("limit DONE is declared `read = \"build\"` (moved already)")),
            "a pending limit whose snapshot field is read is stale",
            &findings,
        ),
        Err(message) => vec![message],
    }
}

/// WAITING's field is read in a comment, in a test and in a snapshot of a site's own: it has not
/// moved; MOVED's and DONE's are read, so they have.
fn case_unmoved(corpus: &Corpus) -> Vec<String> {
    let findings = match findings_of(corpus, &BTreeMap::new(), FIXTURE_ALLOWED, FIXTURE_OWN) {
        Ok(findings) => findings,
        Err(message) => return vec![message],
    };
    let mut failures = expect(
        findings
            .iter()
            .any(|f| f.contains("snapshot field of WAITING")),
        "a limit declared read whose field nothing reads is refused",
        &findings,
    );
    failures.extend(expect(
        !findings
            .iter()
            .any(|f| f.contains("snapshot field of MOVED") || f.contains("snapshot field of DONE")),
        "a limit whose field is read is not refused as unmoved",
        &findings,
    ));
    failures
}

/// Unlisted, the site's read of its own snapshot reads as a machine's.
fn case_unlisted_own(corpus: &Corpus) -> Vec<String> {
    match findings_of(corpus, &pending(&[]), FIXTURE_ALLOWED, &[]) {
        Ok(findings) => expect(
            findings.iter().any(|f| {
                f.contains("limit WAITING is declared") && f.contains("(crates/a/src/lib.rs:")
            }),
            "a read of a snapshot no site lists moves the limit",
            &findings,
        ),
        Err(message) => vec![message],
    }
}

/// A pending name that is no limit is refused.
fn case_no_limit(corpus: &Corpus) -> Vec<String> {
    let pending = pending(&[("NOPE", "a typo")]);
    match findings_of(corpus, &pending, FIXTURE_ALLOWED, FIXTURE_OWN) {
        Ok(findings) => expect(
            findings
                .iter()
                .any(|f| f.contains("says NOPE is read from the build")),
            "a pending name that is no limit is refused",
            &findings,
        ),
        Err(message) => vec![message],
    }
}

/// A listed site with no read is stale.
fn case_stale(corpus: &Corpus) -> Vec<String> {
    let mut stale = FIXTURE_ALLOWED.to_vec();
    stale.push(Site::new(
        "crates/a/src/lib.rs",
        "gone",
        "a creator that left",
    ));
    match findings_of(corpus, &pending(&[]), &stale, FIXTURE_OWN) {
        Ok(findings) => expect(
            findings
                .iter()
                .any(|f| f.contains("gone reads the build no longer")),
            "a listed site with no read is stale",
            &findings,
        ),
        Err(message) => vec![message],
    }
}

/// A listed own-snapshot site with no read is stale.
fn case_stale_own(corpus: &Corpus) -> Vec<String> {
    let mut stale = FIXTURE_OWN.to_vec();
    stale.push(Site::new("crates/a/src/lib.rs", "gone", "a site that left"));
    match findings_of(corpus, &pending(&[]), FIXTURE_ALLOWED, &stale) {
        Ok(findings) => expect(
            findings.iter().any(|f| {
                f.contains("own-snapshot site crates/a/src/lib.rs :: gone reads no snapshot field")
            }),
            "a listed own-snapshot site with no read is stale",
            &findings,
        ),
        Err(message) => vec![message],
    }
}

/// An entry with no reason and a duplicate are refused.
fn case_incomplete(corpus: &Corpus) -> Vec<String> {
    let mut bad = vec![
        Site::new("crates/a/src/lib.rs", "creator", " "),
        Site::new("crates/a/src/lib.rs", "creator", "twice"),
    ];
    bad.extend_from_slice(&FIXTURE_ALLOWED[1..]);
    match findings_of(corpus, &pending(&[]), &bad, FIXTURE_OWN) {
        Ok(findings) => expect(
            findings.iter().any(|f| f.contains("states no reason"))
                && findings.iter().any(|f| f.contains("listed twice")),
            "an entry with no reason and a duplicate are refused",
            &findings,
        ),
        Err(message) => vec![message],
    }
}

/// The declaration's pending set: every limit a later stage decides that is read from the build.
fn case_declared_pending() -> Vec<String> {
    let row = |id: &str, storage: &str, read: Option<&str>| LimitRow {
        id: id.to_string(),
        storage: storage.to_string(),
        read: read.map(str::to_string),
    };
    let rows = [
        row("A", "both", Some("snapshot")),
        row("B", "quota", Some("build")),
        row("C", "capacity", None),
    ];
    let got = declared_pending(&rows, NOT_MOVED);
    let want = BTreeMap::from([("B".to_string(), NOT_MOVED.to_string())]);
    match got {
        Ok(got) if got == want => Vec::new(),
        Ok(got) => vec![format!(
            "the pending set is the limits declared read from the build, got {{{}}}",
            got.iter()
                .map(|(k, v)| format!("{}: {}", py_str(k), py_str(v)))
                .collect::<Vec<_>>()
                .join(", ")
        )],
        Err(message) => vec![message],
    }
}

#[cfg(test)]
mod tests {
    use super::{
        case_declared_pending, case_incomplete, case_moved, case_no_limit, case_pending,
        case_reads, case_stale, case_stale_own, case_unlisted_own, case_unmoved, changed, check,
        fixture, is_storage, list_findings, pending, production, reads, Site, ALLOWED, CASES,
        FIXTURE_ALLOWED, GATE,
    };
    use crate::gate::Moved;
    use std::collections::BTreeMap;
    use wz_corpus::Corpus;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "limit_read_gate");
    }

    fn holds(case: fn(&Corpus) -> Vec<String>) {
        assert_eq!(case(&fixture()), Vec::<String>::new());
    }

    #[test]
    fn limit_read_answers_a_change_for_the_sources_it_moves() {
        let tree = fixture();
        let files = production(&tree).unwrap();
        let said = |path: &str, allowed: &[Site]| -> Vec<String> {
            changed(
                &tree,
                &files,
                &Moved::of(&[path]),
                || Ok(pending(&[])),
                allowed,
            )
            .unwrap()
            .into_iter()
            .map(|found| found.key)
            .collect()
        };
        // Red if a line is part of the key, or the limit declared read from the build is found.
        assert_eq!(
            said("crates/a/src/lib.rs", FIXTURE_ALLOWED),
            ["crates/a/src/lib.rs: MOVED in machine"]
        );
        assert_eq!(said("crates/b/src/lib.rs", FIXTURE_ALLOWED), [""; 0]);
        // Red if a listed site outlives the read a change takes out of it, or its file.
        let gone = [
            Site::new("crates/a/src/lib.rs", "machine", "a machine"),
            Site::new("crates/a/src/lib.rs", "fill", "sizes storage"),
            Site::new("crates/b/src/lib.rs", "gone", "a file no longer there"),
        ];
        let listed: Vec<Site> = FIXTURE_ALLOWED.iter().chain(&gone).copied().collect();
        let stale = said("crates/a/src/lib.rs", &listed);
        assert!(
            stale.len() == 1 && stale[0].contains(":: fill"),
            "{stale:?}"
        );
        assert_eq!(said("crates/b/src/lib.rs", &listed).len(), 1);
    }

    #[test]
    fn limit_read_screens_a_change_and_judges_what_the_screen_finds() {
        let tree = Corpus::in_memory([
            (
                super::GENERATED,
                "impl LimitSpec for A { const LIMIT: &'static str = \"MOVED\"; }\n",
            ),
            (
                super::DECL,
                "[[limit]]\nid = \"MOVED\"\nstorage = \"limit\"\nread = \"snapshot\"\n",
            ),
            ("crates/a/Cargo.toml", "[package]\nname = \"a\"\n"),
            (
                "crates/a/src/lib.rs",
                "#[cfg(test)]\nmod only;\nmod kept;\n",
            ),
            (
                "crates/a/src/only.rs",
                "fn t() -> usize {\n    caps::MOVED\n}\n",
            ),
            (
                "crates/a/src/kept.rs",
                "fn k() -> usize {\n    caps::MOVED\n}\n",
            ),
        ]);
        let found = |whole: bool, path: &str| {
            let moved = Moved::of(&[path]);
            let said = if whole {
                GATE.change_whole(&tree, &moved)
            } else {
                GATE.change(&tree, &moved)
            };
            said.map(|found| found.unwrap().len())
        };
        assert_eq!(found(false, "crates/a/src/only.rs"), Some(1));
        assert_eq!(found(true, "crates/a/src/only.rs"), Some(0));
        assert_eq!(found(false, "crates/a/src/kept.rs"), Some(1));
        assert_eq!(found(true, "crates/a/src/kept.rs"), Some(1));
        // Red if a source that names no constant needs the generated limits to be judged.
        assert_eq!(found(false, "crates/a/src/lib.rs"), Some(0));
        for path in [super::GENERATED, "crates/a/tests/it.rs", "docs/a.md"] {
            assert_eq!(found(false, path), None, "{path}");
        }
    }

    #[test]
    fn limit_read_finds_every_read_outside_storage_once() {
        holds(case_reads);
    }

    #[test]
    fn limit_read_refuses_the_unlisted_machine_and_allows_a_pending_limit() {
        holds(case_pending);
    }

    #[test]
    fn limit_read_refuses_a_pending_limit_whose_field_is_read() {
        holds(case_moved);
    }

    #[test]
    fn limit_read_refuses_a_limit_whose_field_nothing_reads() {
        holds(case_unmoved);
    }

    #[test]
    fn limit_read_counts_an_unlisted_own_snapshot_as_a_machine() {
        holds(case_unlisted_own);
    }

    #[test]
    fn limit_read_refuses_a_pending_name_that_is_no_limit() {
        holds(case_no_limit);
    }

    #[test]
    fn limit_read_refuses_a_listed_site_with_no_read() {
        holds(case_stale);
    }

    #[test]
    fn limit_read_refuses_a_listed_own_snapshot_site_with_no_read() {
        holds(case_stale_own);
    }

    #[test]
    fn limit_read_refuses_an_entry_with_no_reason_or_listed_twice() {
        holds(case_incomplete);
    }

    #[test]
    fn limit_read_pending_set_is_the_limits_declared_read_from_the_build() {
        assert_eq!(case_declared_pending(), Vec::<String>::new());
    }

    #[test]
    fn limit_read_selftest_runs_every_case() {
        assert_eq!(CASES.len(), 9);
    }

    #[test]
    fn limit_read_tells_storage_from_a_read() {
        let at = |text: &str| text.find("caps::X").unwrap();
        for storage in [
            "[u8; caps::X]",
            "[u8; { caps::X }]",
            "BoundedVec<u8, { caps::X }, P>",
            "Foo::<{ caps::X }>::new()",
            "Map<Row<<P as Store>::Key>, { caps::X }, P>",
        ] {
            assert!(is_storage(storage, at(storage)), "{storage}");
        }
        for read in [
            "n < caps::X",
            "f(n, { caps::X })",
            "v[caps::X - 1]",
            "f(n << 2, { caps::X })",
        ] {
            assert!(!is_storage(read, at(read)), "{read}");
        }
    }

    #[test]
    fn limit_read_counts_every_read_and_stays_quiet_when_all_are_listed() {
        let allowed = [Site::new("crates/a/src/lib.rs", "*", "every one")];
        let own = [Site::new("crates/a/src/lib.rs", "from_env", "its own")];
        let pending = BTreeMap::from([("WAITING".to_string(), "not moved".to_string())]);
        let (findings, count) = check(&fixture(), &pending, &allowed, &own).unwrap();
        assert!(findings.is_empty(), "{findings:?}");
        assert_eq!(count, 8);
    }

    #[test]
    fn limit_read_lists_a_read_with_its_line() {
        let found = reads(&fixture()).unwrap();
        let machine = found.iter().find(|r| r.item == "machine").unwrap();
        assert_eq!((machine.line, machine.name.as_str()), (26, "MOVED"));
    }

    #[test]
    fn limit_read_allowed_list_is_well_formed() {
        assert_eq!(list_findings("allowed", ALLOWED), Vec::<String>::new());
    }

    #[test]
    fn limit_read_cli_prints_the_scripts_help_and_reads_list() {
        use crate::gate::prog;
        let cli = super::GATE.cli();
        assert_eq!(
            cli.help_at(prog(super::GATE), 78),
            "usage: wz-verify limit_read_gate [-h] [--check] [--selftest] [--list [LIMIT]]\n\nR4557 (no register item) -- a table reads its limit from the snapshot its\ncreator hands it,\n\noptions:\n  -h, --help      show this help message and exit\n  --check         hold the crates to the declaration, ALLOWED and\n                  OWN_SNAPSHOTS\n  --selftest      drive every rule over a fixture tree\n  --list [LIMIT]  print every read outside storage, of LIMIT or of every limit\n"
        );
        let argv = |args: &[&str]| args.iter().map(|a| a.to_string()).collect::<Vec<_>>();
        let args = cli
            .parse_at(prog(super::GATE), &argv(&["--l=3", "--check"]), 78)
            .unwrap();
        assert_eq!((args.value("list"), args.flag("check")), (Some("3"), true));
        let bare = cli
            .parse_at(prog(super::GATE), &argv(&["--list", "--check"]), 78)
            .unwrap();
        assert_eq!(bare.value("list"), Some(""));
        let explicit = cli
            .parse_at(prog(super::GATE), &argv(&["--check=1"]), 78)
            .unwrap_err();
        assert_eq!(
            (explicit.code, explicit.stderr.as_str()),
            (2, "usage: wz-verify limit_read_gate [-h] [--check] [--selftest] [--list [LIMIT]]\nwz-verify limit_read_gate: error: argument --check: ignored explicit argument '1'\n")
        );
    }
}
