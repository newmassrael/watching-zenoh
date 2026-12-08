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
    list_findings, list_holds, Arg, Cli, Context, Gate, Origin, Reads, Report, Site, SiteKey,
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
        "crates/wz-app-frame/src/message_catalog.rs",
        "limits_with_messages",
        "the catalog's door reads a deployment's catalog with no session in reach, so it judges a message's replay depth against the build's REPLAY_DEPTH_MAX; the replay cache made on a session judges it again against that session's",
    ),
    Site::new(
        "crates/wz-session-core/src/reply_stage.rs",
        "payload_most",
        "the payload a reply is admitted with on a policy that enforces its capacity: what that policy holds a reply in (a held reply's row, a batch it is encoded into) is sized for the build's MAX_REPLY_PAYLOAD_BYTES, so it keeps the build's value beside the stated one where the profile grows and a statement could raise the bound past it",
    ),
    Site::new(
        "crates/wz-session-core/src/lent_control.rs",
        "NAMED_KEYEXPR_BYTES",
        "the length of the body array a NamedKeyexpr holds (header, widest id, a key of the build's capacity); the constructor refuses past the session's quota, which the domain keeps at most that capacity",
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
        "crates/wz-session-mcu/src/connect_manager.rs",
        "PEERS",
        "a constant that sizes the fixed connect manager's peer and dial tables from the endpoint rows the build sizes",
    ),
    Site::new(
        "crates/wz-admin/src/admin_connect.rs",
        "push_entry",
        "the admin write fills a heapless list of the build's endpoint rows on every backing, and refuses the entry that list has no row for",
    ),
    Site::new(
        "crates/wz-capi-coop/src/arena.rs",
        "MAX_FACE_SETS",
        "a constant that sizes the registry's table of face table sets from the build's faces and task cells; a session's limits hold the faces it admits to fewer through ArenaPlan::of",
    ),
    Site::new(
        "crates/wz-session-core/src/transport_refusal.rs",
        "fmt",
        "a refusal read with its endpoint's text prints the text cut to a LocatorText row of the session's endpoints, whose length is the build's MAX_LOCATOR_LEN, so one refused for its length reads as the part of it a row holds",
    ),
    Site::new(
        "crates/wz-session-core/src/round.rs",
        "_",
        "a build-time assertion on the storage the constant sizes: a record names its callbacks by a u32",
    ),
    Site::new(
        "crates/wz-runtime-coop/src/faces.rs",
        "ENDPOINT_TEXT_ROWS",
        "a constant that sizes the rows of either role's endpoint texts, the larger of the build's two bounds; a session's config holds each role to its own count",
    ),
    Site::new(
        "crates/wz-session-core/src/reply_hold.rs",
        "HOLD_ROW_BYTES",
        "a constant that sizes a held reply's row, its key and its payload at the build's lengths; a session's reply quota holds the replies to fewer",
    ),
    Site::new(
        "crates/wz-session-core/src/session_tables.rs",
        "FILTER_ROWS",
        "a constant that sizes the write filters' table and the Interests' from the build's publishers and queriers; a session's limits hold each kind to fewer",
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
        "crates/wz-capi-pico/src/session.rs",
        "REGION_DIALS",
        "a constant that sizes the dial rows of the regions the build lays out when it is compiled for every shape of session it opens, a text row for each endpoint the build dials at most; a config that dials more than the region's rows is refused at the open (admit_shape)",
    ),
    Site::new(
        "crates/wz-capi-port/src/cancellation.rs",
        "TOKEN_PLACES",
        "a constant that sizes the process's places for cancellation tokens from the build's engine rows and the gets each session's tables hold at most; the places are reserved for the process, apart from any session's limits",
    ),
    Site::new(
        "crates/wz-runtime-coop/src/faces.rs",
        "OWING_WAITS",
        "a constant that sizes the table of waits for an outbound slot, the fewer of the build's outbound slots and its faces",
    ),
    Site::new(
        "crates/wz-runtime-coop/src/session_drive.rs",
        "SERIAL_PATH_LEN",
        "a constant that sizes a serial device path's row, what a locator row of the build's MAX_LOCATOR_LEN leaves after its scheme",
    ),
    Site::new(
        "crates/wz-runtime-coop/src/session_drive.rs",
        "UNIXPIPE_PATH_LEN",
        "a constant that sizes a unixpipe base path's row, what a locator row of the build's MAX_LOCATOR_LEN leaves after its scheme and longest suffix",
    ),
    Site::new(
        "crates/wz-runtime-coop/src/session_drive.rs",
        "UNIXSOCK_PATH_LEN",
        "a constant that sizes a Unix-domain socket path's row, what a locator row of the build's MAX_LOCATOR_LEN leaves after its scheme",
    ),
    Site::new(
        "crates/wz-runtime-coop/src/stream_link.rs",
        "fit",
        "a link's ends are named in rows of the build's MAX_LOCATOR_LEN, so a FIFO whose locator is longer than that row is refused where it is admitted",
    ),
    Site::new(
        "crates/wz-runtime-posix/src/unixpipe.rs",
        "PATH_BUF",
        "a constant that sizes the buffer a FIFO's path is handed to the host in, a locator row of the build's MAX_LOCATOR_LEN and its NUL",
    ),
    Site::new(
        "crates/wz-session-core/src/face_plane.rs",
        "MAX_WATCHERS",
        "a constant that sizes a face plane's list of watchers from the build's listeners of transports and of links; a session's limits hold each kind to fewer",
    ),
    Site::new(
        "crates/wz-capi-pico/src/connectivity.rs",
        "init_at",
        "the connectivity hub's rows are sized by the build's listeners of transports and of links, so each plane is held to the fewer of its session's quota and the build's listeners of it, which a heap build's unbounded quota would pass",
    ),
    Site::new(
        "crates/wz-session-core/src/link.rs",
        "fmt",
        "the message of a locator refused for its length names the length of the build's row it did not fit",
    ),
    Site::new(
        "crates/wz-session-core/src/match_set.rs",
        "SET_WORDS",
        "a constant that sizes a subscriber set's words, a bit for each row of a table of the build's MAX_SUBSCRIPTIONS",
    ),
    Site::new(
        "crates/wz-session-core/src/session_tables.rs",
        "PENDING_GET_ROWS",
        "a constant that sizes the gets' one table from the build's pending queries and liveliness snapshots; a session's limits hold each kind to fewer (TableRows::pending_queries, TableRows::pending_snapshots)",
    ),
    Site::new(
        "crates/wz-session-core/src/link.rs",
        "BOUND",
        "the longest locator a pair held in the link names: the length of the LocatorText row it keeps each end in, which a link's admission asks of its ends as stream_link's fit and udp_link's ends_fit do",
    ),
    Site::new(
        "crates/wz-session-core/src/app_link_table.rs",
        "longest_locator",
        "the row every port holds a locator it is handed in is sized by the build, a group's endpoint to MAX_GROUP_ENDPOINT_LEN and any other link's to MAX_LOCATOR_LEN (LONGEST_LOCATOR sizes the C port's row and the engine's handed text), so a locator past its kind's bound is refused before the program is asked, whichever engine names it",
    ),
    Site::new(
        "crates/wz-session-core/src/ext_listeners.rs",
        "EXT_LISTENER_ROWS",
        "a constant that sizes the extension listener rows a table holds in its own place, the build's advanced subscribers each with its sample-miss listeners; a session's advanced subscribers are held to its limits where their places are taken, and a table on the heap adds blocks past those rows",
    ),
    Site::new(
        "crates/wz-session-core/src/session_tables.rs",
        "SUBSCRIBER_ROWS",
        "a constant that sizes the one table of entities (a const-generic argument of Subscribers) from the build's bounds of the kinds it lays out; a session's limits hold each kind to its own rows (TableRows, SubscriberBounds)",
    ),
    Site::new(
        "crates/wz-session-core/src/session_tables.rs",
        "of_kind",
        "a kind's build bound is its share of the one table's rows (SUBSCRIBER_ROWS is the sum of the four), which holds a table no open has limited yet, one of zero bytes in a region before the open's limit_to; an open's TableRows bound is under it and is the one read once given (subscriber_kind_has_room takes the smaller)",
    ),
    Site::new(
        "crates/wz-session-mcu/src/group_drive.rs",
        "ENTRIES",
        "a constant that sizes the entries a session's open lends the multicast reply queue, the length of its table (a const-generic argument of the BoundedVec it is handed) and the bytes the session's memory counts for it; the session's limits hold the replies to fewer (MulticastReplyQueue::limit_to)",
    ),
    Site::new(
        "crates/wz-session-core/src/session_tables.rs",
        "PINNED_ROWS",
        "a constant that sizes the stack array one pin of the one table of entities fills, the largest of the build's bounds of the kinds a pin reaches (subscribers, liveliness subscribers, queryables); a pin that finds it full leaves the rest of its walk to the next pin",
    ),
    Site::new(
        "crates/wz-capi-coop/src/engine/decl_watch.rs",
        "init_at",
        "the table's rows are an array of the build's MAX_DECL_WATCHES, each written in place where it stays, and the session's quota of watches is held to at most those rows; the session's limit is the one the table answers by (its field most)",
    ),
    Site::new(
        "crates/wz-capi-pico/src/connectivity.rs",
        "ROWS",
        "a constant that sizes a hub's rows in their own place (a const-generic argument of PlacedRows), one for each listener the build admits of the two planes together; a session makes as many of them as its own limits admit (Table::write_in)",
    ),
    Site::new(
        "crates/wz-session-core/src/decl_sink.rs",
        "places",
        "the description of the rows a pair's two lists are lent, the capacity of each column the build sizes; a pair is held to the session's limit once lent (DeclObserverPair::limit_to)",
    ),
    Site::new(
        "crates/wz-session-core/src/reply_hold.rs",
        "_",
        "a build-time assertion on the storage the constant sizes: a held row is linked by its place counted from one, in a u16",
    ),
    Site::new(
        "crates/wz-session-core/src/reply_hold.rs",
        "place",
        "the description of the rows a hold is lent, the capacity of the column the build sizes; a session's reply quota holds the replies to fewer (HeldReplies::count_to)",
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

/// Every production source: under `crates/`, minus the definitions, the integration tests and
/// the files only a test build compiles, in the corpus's order.
fn production(corpus: &Corpus) -> Result<Vec<&SourceFile>, String> {
    let test_only = corpus.test_only_files("crates").map_err(fail)?;
    Ok(corpus
        .rust_sources("crates")
        .into_iter()
        .filter(|f| {
            !DEFINITIONS.contains(&f.path())
                && !is_integration_test(f.path())
                && !test_only.contains(f.path())
        })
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
    let mut used = HashSet::new();
    for read in &found {
        if pending.contains_key(&read.name) {
            continue;
        }
        match allowed
            .iter()
            .find(|site| site.allows(&read.path, &read.item))
        {
            None => findings.push(format!(
                "{}:{} reads the build's {} in `{}`; a table reads the snapshot its creator \
                 hands it (`SessionLimits` / `RuntimeLimits`) and the build only to size \
                 storage. Take the limit from the creator, or list the site in ALLOWED with the \
                 reason it may read the build",
                read.path, read.line, read.name, read.item
            )),
            Some(site) => {
                used.insert(site.key());
            }
        }
    }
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
            findings.push(format!(
                "the allowed site {} :: {} reads the build no longer; take it off ALLOWED",
                site.pattern, site.item
            ));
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

    fn check(&self, cx: &Context) -> Report {
        let result = cx.corpus().map_err(fail).and_then(|corpus| {
            let pending = declared_pending(&tree_rows(corpus)?, NOT_MOVED)
                .map_err(|e| fail(format!("{DECL}: {e}")))?;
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
        case_reads, case_stale, case_stale_own, case_unlisted_own, case_unmoved, check, fixture,
        is_storage, list_findings, reads, Site, ALLOWED, CASES,
    };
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
            "usage: wz-verify limit_read_gate [-h] [--check] [--selftest]\n                                 [--list [LIMIT]]\n\nR4557 (no register item) -- a table reads its limit from the snapshot its\ncreator hands it,\n\noptions:\n  -h, --help      show this help message and exit\n  --check         hold the crates to the declaration, ALLOWED and\n                  OWN_SNAPSHOTS\n  --selftest      drive every rule over a fixture tree\n  --list [LIMIT]  print every read outside storage, of LIMIT or of every limit\n"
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
            (2, "usage: wz-verify limit_read_gate [-h] [--check] [--selftest]\n                                 [--list [LIMIT]]\nwz-verify limit_read_gate: error: argument --check: ignored explicit argument '1'\n")
        );
    }
}
