// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! What the pico C ABI on the cooperative engine allocates after a session opens, counted per
//! operation family.
//!
//! The target is a session that takes every byte it needs when it opens, from the configured
//! limits, and allocates nothing after (`docs/upstream-parity.md` D12). Two sessions open over
//! the program's own transport (an in-memory pipe, `support/pipe_pair.rs`), and once both are open
//! and their routes are made each operation family is counted in `WINDOWS` windows, each a warm-up
//! and then `ROUNDS` rounds with the allocator counting. A family that needs another pair (a group,
//! sessions opened with other settings) is counted on that pair, opened once the one before it is
//! closed (`Stage`). One line per family is printed:
//!
//! ```text
//! no-heap: <family> allocs=<n> bytes=<b> rounds=<r> windows=<k> max_allocs=<m> grown=<g>
//! no-heap: <family> not-built
//! ```
//!
//! `allocs` and `bytes` are the window that allocated least, `max_allocs` the window that
//! allocated most, and `grown` the blocks the family's whole run took and still held at its end,
//! its warm-ups' among them: a table that grows its capacity at its first use after open and keeps
//! it allocates in a warm-up and in no counted round, which only `grown` sees. The threads'
//! interleaving (how many turns the receiving thread takes in a round, what one round's messages
//! leave for the next) only adds allocations to a window and never takes away the ones the
//! operation makes, so the least window is the operation's own cost and is what a
//! row grades; a row locked at 0 grades the most, since it claims no window allocates at all.
//!
//! With `WZ_NO_HEAP_READING` set, the lines are written to the file it names as well.
//!
//! With `WZ_NO_HEAP_SITES` set, every allocation of a family's counted rounds also records its
//! stack. The windows are the reading's own, `WINDOWS` windows of `ROUNDS` rounds each closed
//! after `SETTLE`, so an allocation the reading counts once a window is recorded as well; fewer
//! rounds would miss one made once in a hundred. One `no-heap-site:` line is printed per round
//! and site, the site being the innermost frame of a wz crate and the door the calling thread
//! entered: `per_round` is the fewest allocations a window made there over its rounds, what the
//! gate would read were it the only site, `allocs` all it made and `windows` how many windows
//! made any. The family lines are not printed then, since the records' own allocations fall in
//! the windows; the gate reads no site line.
//! `scripts/lib/no_heap_ratchet_gate.py --check` holds the family lines to
//! `deploy/no_heap_ratchet.json`: the allocations of a round may only fall, and a family that
//! reached 0 stays there. Layer C1nh builds and runs this file; its measuring test is
//! `#[ignore]`d, so a default sweep does not count a process it shares with other tests, and the
//! lane's `--ignored` run leaves out the test of the site lines.
//!
//! Families that share a round are told apart by thread. Of a put round, the allocations of the
//! calling thread are the put's (the program's transport hands the bytes to the other session on
//! the sending thread, so its taking of them counts there too) and those of every other thread are
//! the subscriber's receiving and delivery; of a get round, the calling thread's are the get's and
//! every other thread's are the query's delivery, the queryable's reply and the reply's delivery.
//! Every other family counts every thread.
//!
//! A round that waits to see its sample heard publishes it as one the session is bound to deliver
//! (congestion control BLOCK): every put, delete and publisher such a round goes through. Pico's
//! default, DROP, promises no delivery: a session drops it when another send holds its transmit
//! lock (`Z_ERR_TRANSPORT_TX_FAILED`, as zenoh-pico's put answers then) or when its link has no
//! room within `wait_before_drop` (`Z_OK`), and a loaded host makes either likelier, so a round
//! that asserted the crossing of a DROP sample would read the host's load as a lost one. A
//! dropped publication is not a family of this file: which send it meets is the threads' timing.
//!
//! A family counted over every thread reads what the operation caused only if the sessions'
//! own threads allocate nothing while no call is made: a read task that allocated on each of
//! its turns would add to a round whatever turns the round happened to take, which the host's
//! load and the threads' interleaving decide. The `idle` family holds that: its round is
//! `IDLE_SLICE` with no call made, every thread counted, and it reads 0 when a turn of the
//! sessions' loops allocates nothing.
//!
//! The allocator is installed as this executable's own (`#[global_allocator]`), which is why the
//! file is an executable of its own. A build with the tokio engine runs its sessions there and is
//! not the cooperative engine's, so it compiles none of this file.

#![cfg(not(feature = "engine-tokio"))]

use std::alloc::{GlobalAlloc, Layout};
use std::backtrace::Backtrace;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::ffi::CStr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use wz_capi_pico::abi::z_owned_keyexpr_t;
use wz_capi_pico::{
    z_bytes_copy_from_buf, z_bytes_move, z_declare_keyexpr, z_declare_publisher,
    z_encoding_from_str, z_encoding_move, z_keyexpr_move, z_owned_bytes_t, z_owned_encoding_t,
    z_owned_publisher_t, z_publisher_move, z_put, z_put_options_default, z_put_options_t,
    z_session_loan, z_timestamp_new, z_timestamp_t, z_undeclare_keyexpr, z_undeclare_publisher,
    z_view_keyexpr_loan, Z_OK,
};

#[path = "support/pipe_pair.rs"]
mod pipe_pair;

#[cfg(feature = "multicast-transport")]
use pipe_pair::GroupPair;
use pipe_pair::{
    close_window, count_panics, get, mark_calling_thread, open_window, payload, put, put_delivered,
    reply_closure, view, wait_for, Injecting, Pair, Seen, CONGESTION_BLOCK, DATA_KEY,
    LIVE_ALLOCATIONS, PANICS, WAIT_BOUND,
};

#[global_allocator]
static ALLOCATOR: Sited = Sited;

// ---------------------------------------------------------------------------------------------
// Where the allocations are made, recorded when `WZ_NO_HEAP_SITES` is set.

/// The variable that asks where each counted allocation is made, as well as how many there are.
const SITES_VARIABLE: &str = "WZ_NO_HEAP_SITES";
/// The prefix of a line that says where a round's allocations are made; the gate reads none.
const SITE_PREFIX: &str = "no-heap-site:";
/// No round's counted rounds are running.
const NO_ROUND: usize = usize::MAX;

/// Whether the sites are recorded.
static SITES_ON: AtomicBool = AtomicBool::new(false);
/// The round whose counted rounds are running, as its place in `Round::ALL`, or `NO_ROUND`.
static SITE_ROUND: AtomicUsize = AtomicUsize::new(NO_ROUND);
/// The window of its round that is running, from 0.
static SITE_WINDOW: AtomicUsize = AtomicUsize::new(0);
/// The stack of each recorded allocation with the place of its round and its window, read only
/// once every round has run: reading a stack's symbols takes far longer than capturing it, and a
/// round that took that long would not see its traffic cross within the wait.
static SITES: Mutex<Vec<(usize, usize, Backtrace)>> = Mutex::new(Vec::new());

thread_local! {
    /// Whether this thread is recording a site, whose own allocations are not recorded. A `const`
    /// initialisation of a type with no destructor, so reading it inside the allocator does not
    /// itself allocate.
    static RECORDING: Cell<bool> = const { Cell::new(false) };
}

/// The pair's counting allocator, which also records where each allocation of a counted round
/// is made when the sites are asked for.
struct Sited;

// SAFETY: every call is forwarded to the pair's allocator unchanged; a record only reads the
// stack and writes this file's own table.
unsafe impl GlobalAlloc for Sited {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        record_site();
        unsafe { Injecting.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        record_site();
        unsafe { Injecting.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { Injecting.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        record_site();
        unsafe { Injecting.realloc(ptr, layout, new_size) }
    }
}

/// Record where the allocation being made is, when the sites are asked for and a round's counted
/// rounds are running. The record's own allocations are not recorded.
fn record_site() {
    if !SITES_ON.load(Ordering::Relaxed) {
        return;
    }
    let round = SITE_ROUND.load(Ordering::Relaxed);
    if round == NO_ROUND || RECORDING.with(Cell::get) {
        return;
    }
    RECORDING.with(|recording| recording.set(true));
    let window = SITE_WINDOW.load(Ordering::Relaxed);
    let stack = Backtrace::force_capture();
    SITES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push((round, window, stack));
    RECORDING.with(|recording| recording.set(false));
}

/// A frame's symbol with the `<` of a trait implementation's path taken off.
fn bare(symbol: &str) -> &str {
    symbol.trim_start_matches('<')
}

/// Where an allocation was made, read off its stack: the innermost frame of a wz crate, with its
/// place in the source where the stack has one, and the outermost frame of the library, which on
/// the calling thread is the door the program called.
fn site_of(stack: &str) -> String {
    let mut frames: Vec<(&str, Option<&str>)> = Vec::new();
    for line in stack.lines().map(str::trim) {
        if let Some(at) = line.strip_prefix("at ") {
            if let Some(last) = frames.last_mut() {
                last.1.get_or_insert(at);
            }
        } else if let Some((index, symbol)) = line.split_once(": ") {
            if !index.is_empty() && index.bytes().all(|byte| byte.is_ascii_digit()) {
                frames.push((symbol, None));
            }
        }
    }
    let inner = frames
        .iter()
        .find(|(symbol, _)| bare(symbol).starts_with("wz_"));
    let door = frames
        .iter()
        .rev()
        .find(|(symbol, _)| bare(symbol).starts_with("wz_capi_pico::"));
    let place = |at: &Option<&str>| {
        at.map(|at| {
            at.rsplit_once("crates/")
                .map_or(at, |(_, rest)| rest)
                .to_owned()
        })
        .unwrap_or_default()
    };
    match (inner, door) {
        (Some((symbol, at)), Some((door, _))) => format!("{symbol} [{}] <- {door}", place(at)),
        (Some((symbol, at)), None) => format!("{symbol} [{}]", place(at)),
        (None, _) => String::from("(no wz frame)"),
    }
}

/// The `no-heap-site:` lines of the recorded allocations, each its round's place in
/// `Round::ALL`, its window and its site: one line a round and site, a round's sites with the
/// most allocations first. A site's `per_round` is read as the reading is, from the window that
/// made fewest there, so a site of every window reads what a family of that one site reads.
fn site_lines(records: impl IntoIterator<Item = (usize, usize, String)>) -> Vec<String> {
    let mut sites: BTreeMap<(usize, String), [u64; WINDOWS]> = BTreeMap::new();
    for (round, window, site) in records {
        sites.entry((round, site)).or_insert([0; WINDOWS])[window] += 1;
    }
    let mut rows: Vec<(usize, u64, u64, usize, String)> = sites
        .into_iter()
        .map(|((round, site), made)| {
            let total: u64 = made.iter().sum();
            let least = made.iter().copied().min().unwrap_or(0);
            let windows = made.iter().filter(|count| **count > 0).count();
            (round, total, least, windows, site)
        })
        .collect();
    rows.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
    rows.into_iter()
        .map(|(round, total, least, windows, site)| {
            let name = Round::ALL
                .get(round)
                .map_or_else(|| String::from("?"), |round| format!("{round:?}"));
            let per_round = least as f64 / ROUNDS as f64;
            format!(
                "{SITE_PREFIX} {name} per_round={per_round:.2} allocs={total} \
                 windows={windows}/{WINDOWS} {site}"
            )
        })
        .collect()
}

/// Rounds of each family run before the count, so that what the library makes on the first
/// exchanges (a route, a buffer grown to its size) is made, and rounds counted.
const WARM_UP: usize = 20;
const ROUNDS: usize = 100;
/// The windows a family is counted in.
const WINDOWS: usize = 5;
/// How long the sessions are left before a window opens, so that what the warm-up started on
/// another thread has ended, and before it closes, so that what its own rounds started is counted
/// in it rather than lost from it, which would let a window read below the operation's cost.
const SETTLE: Duration = Duration::from_millis(100);
/// The prefix of every line the gate reads.
const PREFIX: &str = "no-heap:";
/// The variable that names a file the lines are written to as well, which the lane hands the gate.
const READING_VARIABLE: &str = "WZ_NO_HEAP_READING";

/// A key a declaration under count names, and none of the pair's own entities matches. Synthetic.
const DECLARED: &CStr = c"noheap/declared";

/// The encoding a put of the `put-encoded` family carries: a known id and a schema, which the put
/// carries on the wire. Synthetic.
const ENCODED: &CStr = c"text/plain;utf8";

/// The prefix of `DATA_KEY` the dialler declares, and the rest of the key after it: a put on the
/// key made from the declaration names its id and the rest, which the listener composes.
const COMPOSED_PREFIX: &CStr = c"faults";
const COMPOSED_REST: &str = "/data";

/// The dialler's declaration of `COMPOSED_PREFIX`, and `DATA_KEY` made from it with
/// `COMPOSED_REST`, which keeps the declaration.
unsafe fn composed_key(pair: &Pair) -> (z_owned_keyexpr_t, z_owned_keyexpr_t) {
    let prefix_view = view(COMPOSED_PREFIX);
    let mut prefix: z_owned_keyexpr_t = std::mem::zeroed();
    assert_eq!(
        z_declare_keyexpr(
            z_session_loan(pair.dialler()),
            &mut prefix,
            z_view_keyexpr_loan(&prefix_view),
        ),
        Z_OK,
        "the prefix of the key the listener hears is declared"
    );
    let mut composed: z_owned_keyexpr_t = std::mem::zeroed();
    assert_eq!(
        wz_capi_pico::z_keyexpr_concat(
            &mut composed,
            wz_capi_pico::z_keyexpr_loan(&prefix),
            COMPOSED_REST.as_ptr().cast(),
            COMPOSED_REST.len(),
        ),
        Z_OK,
        "the key the listener hears is made from the declaration"
    );
    (prefix, composed)
}

/// One round of the `idle` family: this long with no call made.
const IDLE_SLICE: Duration = Duration::from_millis(10);

/// The room a put near the batch limit leaves for the frame and message headers around its
/// payload, so that the payload with them fits one batch of the build.
const BATCH_HEADROOM: usize = 64;

/// What a family's rounds do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Round {
    Idle,
    PublisherDeclare,
    PutSmall,
    PutBatch,
    Get,
    KeyexprDeclare,
    LivelinessToken,
    LivelinessGet,
    E2e,
    Replay,
    ConfigDocument,
    SubscriberDeclare,
    QueryableDeclare,
    MatchingListener,
    LivelinessSubscriber,
    QuerierDeclare,
    QuerierGet,
    ConfigClone,
    PublisherPut,
    Delete,
    PutEncoded,
    PutTimestamped,
    PutComposed,
    AdvancedPut,
    AdvancedHistory,
    GroupReceive,
    TransportEventsListener,
    DeclWatch,
    E2eSenderDemux,
    E2eSupervision,
    InstanceKey,
    MessagePayload,
    SharedKeyIds,
    LinkUdp,
    TimeBaseAdvanced,
}

impl Round {
    /// Every round, in the order they are counted.
    const ALL: [Round; 35] = [
        Round::Idle,
        Round::PublisherDeclare,
        Round::PutSmall,
        Round::PutBatch,
        Round::Get,
        Round::KeyexprDeclare,
        Round::LivelinessToken,
        Round::LivelinessGet,
        Round::E2e,
        Round::Replay,
        Round::ConfigDocument,
        Round::SubscriberDeclare,
        Round::QueryableDeclare,
        Round::MatchingListener,
        Round::LivelinessSubscriber,
        Round::QuerierDeclare,
        Round::QuerierGet,
        Round::ConfigClone,
        Round::PublisherPut,
        Round::Delete,
        Round::PutEncoded,
        Round::PutTimestamped,
        Round::PutComposed,
        Round::AdvancedPut,
        Round::AdvancedHistory,
        Round::GroupReceive,
        Round::TransportEventsListener,
        Round::DeclWatch,
        Round::E2eSenderDemux,
        Round::E2eSupervision,
        Round::InstanceKey,
        Round::MessagePayload,
        Round::SharedKeyIds,
        Round::LinkUdp,
        Round::TimeBaseAdvanced,
    ];

    /// The stage whose pair the round calls through.
    fn stage(self) -> Stage {
        match self {
            Round::GroupReceive => Stage::Group,
            Round::SharedKeyIds => Stage::SharedKeyIds,
            Round::LinkUdp => Stage::Udp,
            Round::TimeBaseAdvanced => Stage::TimeBase,
            _ => Stage::Pipe,
        }
    }

    /// Whether the build has the capability the round exercises.
    fn built(self) -> bool {
        match self {
            Round::LivelinessToken => cfg!(feature = "liveliness"),
            Round::LivelinessGet => cfg!(feature = "liveliness-get"),
            Round::E2e => cfg!(all(feature = "e2e-sender", feature = "e2e-receiver")),
            Round::Replay => cfg!(feature = "replay-cache"),
            Round::ConfigDocument => cfg!(feature = "config-document"),
            Round::QueryableDeclare => cfg!(feature = "queryable"),
            Round::LivelinessSubscriber => cfg!(feature = "liveliness"),
            Round::QuerierDeclare | Round::QuerierGet => cfg!(feature = "query"),
            Round::AdvancedPut | Round::AdvancedHistory => cfg!(feature = "advanced"),
            Round::GroupReceive => cfg!(feature = "multicast-transport"),
            Round::TransportEventsListener => cfg!(feature = "connectivity"),
            Round::DeclWatch => cfg!(any(
                feature = "remote-declaration-watch",
                feature = "declarations-synced-event"
            )),
            Round::E2eSenderDemux => {
                cfg!(all(feature = "e2e-sender", feature = "e2e-sender-demux"))
            }
            Round::E2eSupervision => cfg!(feature = "e2e-supervision"),
            Round::MessagePayload => cfg!(feature = "message-payload"),
            Round::SharedKeyIds => cfg!(feature = "shared-key-ids"),
            Round::LinkUdp => cfg!(all(feature = "link-udp", feature = "udp-listen")),
            Round::TimeBaseAdvanced => cfg!(feature = "time-base"),
            Round::InstanceKey => {
                cfg!(all(
                    feature = "instance-key",
                    feature = "e2e-sender",
                    feature = "e2e-receiver"
                ))
            }
            Round::Idle
            | Round::PublisherDeclare
            | Round::PutSmall
            | Round::PutBatch
            | Round::Get
            | Round::KeyexprDeclare
            | Round::SubscriberDeclare
            | Round::MatchingListener
            | Round::ConfigClone
            | Round::PublisherPut
            | Round::Delete
            | Round::PutEncoded
            | Round::PutTimestamped
            | Round::PutComposed => true,
        }
    }
}

/// Which allocations of its round a family counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    /// Every thread's.
    All,
    /// The calling thread's.
    Calling,
    /// Every thread's but the calling one's.
    Others,
}

/// The operation families the gate holds, each named as `deploy/no_heap_ratchet.json` names it.
const FAMILIES: [(&str, Round, Part); 39] = [
    ("idle", Round::Idle, Part::All),
    ("publisher-declare", Round::PublisherDeclare, Part::All),
    ("put-small", Round::PutSmall, Part::Calling),
    ("subscriber-receive-small", Round::PutSmall, Part::Others),
    ("put-batch", Round::PutBatch, Part::Calling),
    ("subscriber-receive-batch", Round::PutBatch, Part::Others),
    ("get", Round::Get, Part::Calling),
    ("queryable-reply", Round::Get, Part::Others),
    ("keyexpr-declare", Round::KeyexprDeclare, Part::All),
    ("liveliness-token", Round::LivelinessToken, Part::All),
    ("liveliness-get", Round::LivelinessGet, Part::All),
    ("e2e", Round::E2e, Part::All),
    ("replay", Round::Replay, Part::All),
    ("config-document", Round::ConfigDocument, Part::All),
    ("subscriber-declare", Round::SubscriberDeclare, Part::All),
    ("queryable-declare", Round::QueryableDeclare, Part::All),
    ("matching-listener", Round::MatchingListener, Part::All),
    (
        "liveliness-subscriber",
        Round::LivelinessSubscriber,
        Part::All,
    ),
    ("querier-declare", Round::QuerierDeclare, Part::All),
    ("querier-get", Round::QuerierGet, Part::Calling),
    ("config-clone", Round::ConfigClone, Part::All),
    ("publisher-put", Round::PublisherPut, Part::Calling),
    ("delete", Round::Delete, Part::Calling),
    ("put-encoded", Round::PutEncoded, Part::Calling),
    ("put-timestamped", Round::PutTimestamped, Part::Calling),
    // What the listener's receive takes of a put whose key it composes from the dialler's
    // declaration of a prefix and the rest of the key the put names.
    (
        "subscriber-receive-composed",
        Round::PutComposed,
        Part::Others,
    ),
    ("advanced-put", Round::AdvancedPut, Part::Calling),
    (
        "advanced-subscriber-receive",
        Round::AdvancedPut,
        Part::Others,
    ),
    (
        "advanced-subscriber-history",
        Round::AdvancedHistory,
        Part::All,
    ),
    // What a group member's receive takes: the datagram read where it lies and handed to the
    // subscriber, on the receiving member's threads.
    ("group-receive", Round::GroupReceive, Part::Others),
    (
        "transport-events-listener",
        Round::TransportEventsListener,
        Part::All,
    ),
    // A watch of the peer's subscribers declared, told of one the peer declares and retracts, and
    // dropped.
    ("decl-watch", Round::DeclWatch, Part::All),
    ("e2e-sender-demux", Round::E2eSenderDemux, Part::All),
    ("e2e-supervision", Round::E2eSupervision, Part::All),
    ("instance-key", Round::InstanceKey, Part::All),
    ("message-payload", Round::MessagePayload, Part::All),
    // A put by a key's shared id and its reading by the listener that holds the dictionary, on
    // sessions opened with it.
    ("shared-key-ids", Round::SharedKeyIds, Part::All),
    // A put over a unicast UDP link of the host's sockets and its delivery to the listener.
    ("link-udp", Round::LinkUdp, Part::All),
    // The program's word that its time moved on, to two sessions on its time base, and what their
    // read tasks do when it wakes them.
    ("time-base-advanced", Round::TimeBaseAdvanced, Part::All),
];

/// The allocations and bytes of `part` of what a window saw.
fn part_of(seen: &Seen, part: Part) -> (u64, u64) {
    match part {
        Part::All => (seen.allocations, seen.bytes),
        Part::Calling => (seen.calling_allocations, seen.calling_bytes),
        Part::Others => (
            seen.allocations - seen.calling_allocations,
            seen.bytes - seen.calling_bytes,
        ),
    }
}

/// The allocations and bytes of `part` in the window of `windows` that allocated least (of two as
/// few, the one of fewer bytes), and the allocations of the window that allocated most.
fn reading_of(windows: &[Seen], part: Part) -> (u64, u64, u64) {
    let counts = windows.iter().map(|seen| part_of(seen, part));
    let (allocs, bytes) = counts.clone().min().expect("a family has a window");
    let most = counts.map(|(n, _)| n).max().unwrap_or(allocs);
    (allocs, bytes, most)
}

// ---------------------------------------------------------------------------------------------
// The capabilities beyond the pair's own, set up once before their rounds.

/// The key the listening session holds a token on, which a liveliness get finds. Synthetic.
#[cfg(feature = "liveliness-get")]
const ALIVE: &CStr = c"noheap/alive";

/// Whether the listening session answers the dialler's liveliness get. A session answers a peer's
/// Interest on a unicast face only with the `interest-answer` capability and its policy on, which
/// the bench states where the build has the door for it (`bench_config`) and the build's
/// policy (`SessionPolicy::from_build`) states otherwise. Without it the session answers none, as zenoh-pico's unicast
/// session answers none, and the get ends at its timeout with no token.
#[cfg(feature = "liveliness-get")]
fn listener_answers() -> bool {
    cfg!(feature = "interest-answer")
        && (cfg!(feature = "config-policy")
            || wz_session_core::policy::SessionPolicy::from_build().interest_answer())
}

/// The timeout of a liveliness get no session answers: the round waits for its end, which only
/// the timeout brings.
#[cfg(feature = "liveliness-get")]
const UNANSWERED_GET_TIMEOUT_MS: u64 = 20;

/// A two-byte counter last, a 16-bit CRC over the header and the payload, an identifier split in
/// two and XORed with a constant, and a cell whose sender part is derived from the address. Synthetic.
#[cfg(all(feature = "e2e-sender", feature = "e2e-receiver"))]
const E2E_PROFILE: &str = r#"{
  "name": "no-heap-demo",
  "fields": [
    {"name": "length", "bytes": 2},
    {"name": "ident", "bytes": 3, "xor": "0x3C3C3C",
     "split": [{"name": "app", "lsb": 12, "width": 12}, {"name": "msg", "lsb": 0, "width": 12}]},
    {"name": "crc", "bytes": 2},
    {"name": "cell", "bytes": 4,
     "split": [{"name": "kind", "lsb": 28, "width": 4},
               {"name": "sender", "lsb": 0, "width": 28,
                "derive": {"from": "address", "mask": "0x0F00FF00", "xor": "0x77"}}]},
    {"name": "counter", "bytes": 2}
  ],
  "crc": {"field": "crc", "width": 16, "poly": "0x1021", "init": "0xFFFF",
          "refin": false, "refout": false, "xorout": "0x0000",
          "cover": ["length", "ident", "cell", "@payload", "counter"]},
  "length": {"field": "length", "counts": "frame"},
  "counter": {"field": "counter", "max_gap": 2, "timeout_ms": 50},
  "judge": {"ident": "ident", "length": true},
  "cell": {"field": "cell", "kind": "kind", "sender": "sender"}
}"#;

/// The values the sender writes and the receiver expects. Synthetic.
#[cfg(all(feature = "e2e-sender", feature = "e2e-receiver"))]
const E2E_VALUES: &str =
    r#"{"ident": {"app": 801, "msg": 99}, "cell": {"kind": 5}, "@address": 201986612}"#;

/// The room of a protected frame: the profile's thirteen header bytes and the payload.
#[cfg(all(feature = "e2e-sender", feature = "e2e-receiver"))]
const E2E_FRAME_ROOM: usize = 64;

/// A sender and a receiver of one profile, and the clock the receiver judges by.
#[cfg(all(feature = "e2e-sender", feature = "e2e-receiver"))]
struct E2e {
    sender: wz_capi_pico::e2e_sender::zext_owned_e2e_sender_t,
    receiver: wz_capi_pico::e2e_receiver::zext_owned_e2e_receiver_t,
    now_ms: u64,
}

#[cfg(all(feature = "e2e-sender", feature = "e2e-receiver"))]
impl E2e {
    /// The pair whose receiver keeps one stream, named by the caller.
    unsafe fn new() -> Self {
        Self::judged_under(std::ptr::null())
    }

    /// The pair whose receiver keeps one slot per sender, taken by the first intact frame of a
    /// sender: the profile's cell carries the sender identity the slot is keyed by.
    #[cfg(feature = "e2e-sender-demux")]
    unsafe fn sender_keyed() -> Self {
        use wz_capi_pico::e2e_receiver::{
            zext_e2e_receiver_options_default, zext_e2e_receiver_options_t,
            ZEXT_E2E_KEYING_SENDERS_ARRIVAL,
        };
        let mut options: zext_e2e_receiver_options_t = std::mem::zeroed();
        options.struct_size = core::mem::size_of::<zext_e2e_receiver_options_t>();
        zext_e2e_receiver_options_default(&mut options);
        options.keying = ZEXT_E2E_KEYING_SENDERS_ARRIVAL;
        options.streams = 1;
        Self::judged_under(&options)
    }

    /// A sender and a receiver of the synthetic profile, the receiver made under `options` (null:
    /// the defaults).
    unsafe fn judged_under(
        options: *const wz_capi_pico::e2e_receiver::zext_e2e_receiver_options_t,
    ) -> Self {
        use wz_capi_pico::e2e_receiver::zext_e2e_receiver_new;
        use wz_capi_pico::e2e_sender::zext_e2e_sender_new;
        let profile = std::ffi::CString::new(E2E_PROFILE).expect("no NUL in the profile");
        let values = std::ffi::CString::new(E2E_VALUES).expect("no NUL in the values");
        let mut e2e = Self {
            sender: std::mem::zeroed(),
            receiver: std::mem::zeroed(),
            now_ms: 0,
        };
        assert_eq!(
            zext_e2e_sender_new(
                &mut e2e.sender,
                profile.as_ptr(),
                values.as_ptr(),
                std::ptr::null(),
                std::ptr::null_mut(),
            ),
            Z_OK,
            "the sender of the synthetic profile is made"
        );
        assert_eq!(
            zext_e2e_receiver_new(
                &mut e2e.receiver,
                profile.as_ptr(),
                values.as_ptr(),
                options,
                std::ptr::null_mut(),
            ),
            Z_OK,
            "the receiver of the synthetic profile is made"
        );
        e2e
    }

    /// Protect one payload and judge the frame.
    unsafe fn round(&mut self) {
        use wz_capi_pico::e2e_receiver::{
            zext_e2e_receiver_judge, zext_e2e_receiver_loan, zext_e2e_verdict_t, ZEXT_E2E_FIRST,
            ZEXT_E2E_OK,
        };
        use wz_capi_pico::e2e_sender::{zext_e2e_sender_loan, zext_e2e_sender_protect};
        let payload = [0xA5u8; 16];
        let mut frame = [0u8; E2E_FRAME_ROOM];
        let mut written = 0usize;
        assert_eq!(
            zext_e2e_sender_protect(
                zext_e2e_sender_loan(&self.sender),
                0,
                payload.as_ptr(),
                payload.len(),
                frame.as_mut_ptr(),
                frame.len(),
                &mut written,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            ),
            Z_OK,
            "a payload is protected"
        );
        self.now_ms += 1;
        let mut verdict = zext_e2e_verdict_t::default();
        assert_eq!(
            zext_e2e_receiver_judge(
                zext_e2e_receiver_loan(&self.receiver),
                0,
                frame.as_ptr(),
                written,
                self.now_ms,
                &mut verdict,
            ),
            Z_OK,
            "a frame is judged"
        );
        assert!(
            verdict.status == ZEXT_E2E_OK || verdict.status == ZEXT_E2E_FIRST,
            "a frame protected in order is judged in order: {verdict:?}"
        );
    }

    unsafe fn drop_both(mut self) {
        use wz_capi_pico::e2e_receiver::{zext_e2e_receiver_drop, zext_e2e_receiver_move};
        use wz_capi_pico::e2e_sender::{zext_e2e_sender_drop, zext_e2e_sender_move};
        zext_e2e_sender_drop(zext_e2e_sender_move(&mut self.sender));
        zext_e2e_receiver_drop(zext_e2e_receiver_move(&mut self.receiver));
    }
}

/// The schema of the message whose instances a keyer reads, `syn/noheap.proto`, as
/// `protoc --include_imports -o` compiles it. Synthetic.
///
/// ```text
/// syntax = "proto3";
/// package syn.noheap;
/// message Reading {
///   optional uint32 bay = 1;
///   sint32 tilt = 2;
///   bytes body = 3;
/// }
/// ```
#[cfg(all(
    feature = "instance-key",
    feature = "e2e-sender",
    feature = "e2e-receiver"
))]
const INSTANCE_SET: &[u8] = &[
    0x0a, 0x78, 0x0a, 0x10, 0x73, 0x79, 0x6e, 0x2f, 0x6e, 0x6f, 0x68, 0x65, 0x61, 0x70, 0x2e, 0x70,
    0x72, 0x6f, 0x74, 0x6f, 0x12, 0x0a, 0x73, 0x79, 0x6e, 0x2e, 0x6e, 0x6f, 0x68, 0x65, 0x61, 0x70,
    0x22, 0x50, 0x0a, 0x07, 0x52, 0x65, 0x61, 0x64, 0x69, 0x6e, 0x67, 0x12, 0x15, 0x0a, 0x03, 0x62,
    0x61, 0x79, 0x18, 0x01, 0x20, 0x01, 0x28, 0x0d, 0x48, 0x00, 0x52, 0x03, 0x62, 0x61, 0x79, 0x88,
    0x01, 0x01, 0x12, 0x12, 0x0a, 0x04, 0x74, 0x69, 0x6c, 0x74, 0x18, 0x02, 0x20, 0x01, 0x28, 0x11,
    0x52, 0x04, 0x74, 0x69, 0x6c, 0x74, 0x12, 0x12, 0x0a, 0x04, 0x62, 0x6f, 0x64, 0x79, 0x18, 0x03,
    0x20, 0x01, 0x28, 0x0c, 0x52, 0x04, 0x62, 0x6f, 0x64, 0x79, 0x42, 0x06, 0x0a, 0x04, 0x5f, 0x62,
    0x61, 0x79, 0x62, 0x06, 0x70, 0x72, 0x6f, 0x74, 0x6f, 0x33,
];

/// Three bays and two tilts: six instances, the tilt varying fastest. Synthetic.
#[cfg(all(
    feature = "instance-key",
    feature = "e2e-sender",
    feature = "e2e-receiver"
))]
const INSTANCE_DESCRIPTION: &CStr = cr#"{
  "message": "syn.noheap.Reading",
  "fields": [
    {"path": "bay", "values": [12, 30, 44]},
    {"path": "tilt", "values": [-3, 5]}
  ],
  "report_interval_ms": 1000
}"#;

/// How many instances `INSTANCE_DESCRIPTION` makes: the streams the sender and the receiver keep.
#[cfg(all(
    feature = "instance-key",
    feature = "e2e-sender",
    feature = "e2e-receiver"
))]
const INSTANCES: usize = 6;

/// A reading of bay 12 and tilt -3 (zigzagged to 5), with a body of one byte: instance 0, laid by
/// hand.
#[cfg(all(
    feature = "instance-key",
    feature = "e2e-sender",
    feature = "e2e-receiver"
))]
const INSTANCE_PAYLOAD: [u8; 7] = [0x08, 0x0C, 0x10, 0x05, 0x1A, 0x01, 0x61];

/// A keyer at each end of a message whose instances are streams of the end-to-end doors: the
/// sending one protects a payload on its instance's counter, the receiving one judges the frame
/// in its instance's stream.
#[cfg(all(
    feature = "instance-key",
    feature = "e2e-sender",
    feature = "e2e-receiver"
))]
struct Keyed {
    sending: wz_capi_pico::instance_key::zext_owned_instance_keyer_t,
    receiving: wz_capi_pico::instance_key::zext_owned_instance_keyer_t,
    sender: wz_capi_pico::e2e_sender::zext_owned_e2e_sender_t,
    receiver: wz_capi_pico::e2e_receiver::zext_owned_e2e_receiver_t,
    now_ms: u64,
}

#[cfg(all(
    feature = "instance-key",
    feature = "e2e-sender",
    feature = "e2e-receiver"
))]
impl Keyed {
    unsafe fn new() -> Self {
        use wz_capi_pico::e2e_receiver::{
            zext_e2e_receiver_new, zext_e2e_receiver_options_default, zext_e2e_receiver_options_t,
        };
        use wz_capi_pico::e2e_sender::{
            zext_e2e_sender_new, zext_e2e_sender_options_default, zext_e2e_sender_options_t,
        };
        let profile = std::ffi::CString::new(E2E_PROFILE).expect("no NUL in the profile");
        let values = std::ffi::CString::new(E2E_VALUES).expect("no NUL in the values");
        let mut keyed = Self {
            sending: Self::keyer(),
            receiving: Self::keyer(),
            sender: std::mem::zeroed(),
            receiver: std::mem::zeroed(),
            now_ms: 0,
        };
        let mut sending: zext_e2e_sender_options_t = std::mem::zeroed();
        sending.struct_size = core::mem::size_of::<zext_e2e_sender_options_t>();
        zext_e2e_sender_options_default(&mut sending);
        sending.streams = INSTANCES;
        assert_eq!(
            zext_e2e_sender_new(
                &mut keyed.sender,
                profile.as_ptr(),
                values.as_ptr(),
                &sending,
                std::ptr::null_mut(),
            ),
            Z_OK,
            "a sender of a stream per instance is made"
        );
        let mut receiving: zext_e2e_receiver_options_t = std::mem::zeroed();
        receiving.struct_size = core::mem::size_of::<zext_e2e_receiver_options_t>();
        zext_e2e_receiver_options_default(&mut receiving);
        receiving.streams = INSTANCES;
        assert_eq!(
            zext_e2e_receiver_new(
                &mut keyed.receiver,
                profile.as_ptr(),
                values.as_ptr(),
                &receiving,
                std::ptr::null_mut(),
            ),
            Z_OK,
            "a receiver of a stream per instance is made"
        );
        keyed
    }

    /// A keyer of `INSTANCE_DESCRIPTION` over `INSTANCE_SET`, keeping no last values.
    unsafe fn keyer() -> wz_capi_pico::instance_key::zext_owned_instance_keyer_t {
        use wz_capi_pico::instance_key::zext_instance_keyer_from_descriptor_set;
        let mut keyer: wz_capi_pico::instance_key::zext_owned_instance_keyer_t = std::mem::zeroed();
        assert_eq!(
            zext_instance_keyer_from_descriptor_set(
                &mut keyer,
                INSTANCE_SET.as_ptr(),
                INSTANCE_SET.len(),
                INSTANCE_DESCRIPTION.as_ptr(),
                std::ptr::null(),
                std::ptr::null_mut(),
            ),
            Z_OK,
            "a keyer of the synthetic schema is made"
        );
        keyer
    }

    /// Protect the payload on its instance's stream and judge the frame in the same instance's.
    unsafe fn round(&mut self) {
        use wz_capi_pico::e2e_receiver::{
            zext_e2e_receiver_loan, zext_e2e_verdict_t, ZEXT_E2E_FIRST, ZEXT_E2E_OK,
        };
        use wz_capi_pico::e2e_sender::zext_e2e_sender_loan;
        use wz_capi_pico::instance_key::{
            zext_instance_key_t, zext_instance_keyer_judge, zext_instance_keyer_loan,
            zext_instance_keyer_protect, ZEXT_INSTANCE_KEY_INDEXED,
        };
        let mut frame = [0u8; E2E_FRAME_ROOM];
        let mut written = 0usize;
        let mut key = zext_instance_key_t::default();
        assert_eq!(
            zext_instance_keyer_protect(
                zext_instance_keyer_loan(&self.sending),
                zext_e2e_sender_loan(&self.sender),
                INSTANCE_PAYLOAD.as_ptr(),
                INSTANCE_PAYLOAD.len(),
                self.now_ms,
                frame.as_mut_ptr(),
                frame.len(),
                &mut written,
                std::ptr::null_mut(),
                &mut key,
            ),
            Z_OK,
            "a payload is protected on its instance's stream"
        );
        assert_eq!((key.status, key.instance), (ZEXT_INSTANCE_KEY_INDEXED, 0));
        self.now_ms += 1;
        let mut verdict = zext_e2e_verdict_t::default();
        assert_eq!(
            zext_instance_keyer_judge(
                zext_instance_keyer_loan(&self.receiving),
                zext_e2e_receiver_loan(&self.receiver),
                frame.as_ptr(),
                written,
                self.now_ms,
                &mut key,
                &mut verdict,
            ),
            Z_OK,
            "a frame is judged in its instance's stream"
        );
        assert_eq!((key.status, key.instance), (ZEXT_INSTANCE_KEY_INDEXED, 0));
        assert!(
            verdict.status == ZEXT_E2E_OK || verdict.status == ZEXT_E2E_FIRST,
            "a frame protected in order is judged in order: {verdict:?}"
        );
    }

    unsafe fn drop_all(mut self) {
        use wz_capi_pico::e2e_receiver::{zext_e2e_receiver_drop, zext_e2e_receiver_move};
        use wz_capi_pico::e2e_sender::{zext_e2e_sender_drop, zext_e2e_sender_move};
        use wz_capi_pico::instance_key::{zext_instance_keyer_drop, zext_instance_keyer_move};
        zext_instance_keyer_drop(zext_instance_keyer_move(&mut self.sending));
        zext_instance_keyer_drop(zext_instance_keyer_move(&mut self.receiving));
        zext_e2e_sender_drop(zext_e2e_sender_move(&mut self.sender));
        zext_e2e_receiver_drop(zext_e2e_receiver_move(&mut self.receiver));
    }
}

/// A catalog the payloads are of: the catalog reader's synthetic one, whose first message is put on
/// `demo/catalog/pose`.
#[cfg(feature = "message-payload")]
const CATALOG: &str = include_str!("../../wz-app-frame/catalog/synthetic.json5");

/// The schema of the catalog message's payload, `syn/noheap.proto`, as
/// `protoc --include_imports -o` compiles it. Synthetic.
///
/// ```text
/// syntax = "proto3";
/// package syn.noheap;
/// message Point {
///   sint32 x = 1;
///   sint32 y = 2;
/// }
/// message Pose {
///   uint32 serial = 1;
///   int32 offset = 2;
///   string label = 5;
///   Point origin = 8;
/// }
/// ```
#[cfg(feature = "message-payload")]
const PAYLOAD_SET: &[u8] = &[
    0x0a, 0xc4, 0x01, 0x0a, 0x10, 0x73, 0x79, 0x6e, 0x2f, 0x6e, 0x6f, 0x68, 0x65, 0x61, 0x70, 0x2e,
    0x70, 0x72, 0x6f, 0x74, 0x6f, 0x12, 0x0a, 0x73, 0x79, 0x6e, 0x2e, 0x6e, 0x6f, 0x68, 0x65, 0x61,
    0x70, 0x22, 0x23, 0x0a, 0x05, 0x50, 0x6f, 0x69, 0x6e, 0x74, 0x12, 0x0c, 0x0a, 0x01, 0x78, 0x18,
    0x01, 0x20, 0x01, 0x28, 0x11, 0x52, 0x01, 0x78, 0x12, 0x0c, 0x0a, 0x01, 0x79, 0x18, 0x02, 0x20,
    0x01, 0x28, 0x11, 0x52, 0x01, 0x79, 0x22, 0x77, 0x0a, 0x04, 0x50, 0x6f, 0x73, 0x65, 0x12, 0x16,
    0x0a, 0x06, 0x73, 0x65, 0x72, 0x69, 0x61, 0x6c, 0x18, 0x01, 0x20, 0x01, 0x28, 0x0d, 0x52, 0x06,
    0x73, 0x65, 0x72, 0x69, 0x61, 0x6c, 0x12, 0x16, 0x0a, 0x06, 0x6f, 0x66, 0x66, 0x73, 0x65, 0x74,
    0x18, 0x02, 0x20, 0x01, 0x28, 0x05, 0x52, 0x06, 0x6f, 0x66, 0x66, 0x73, 0x65, 0x74, 0x12, 0x14,
    0x0a, 0x05, 0x6c, 0x61, 0x62, 0x65, 0x6c, 0x18, 0x05, 0x20, 0x01, 0x28, 0x09, 0x52, 0x05, 0x6c,
    0x61, 0x62, 0x65, 0x6c, 0x12, 0x29, 0x0a, 0x06, 0x6f, 0x72, 0x69, 0x67, 0x69, 0x6e, 0x18, 0x08,
    0x20, 0x01, 0x28, 0x0b, 0x32, 0x11, 0x2e, 0x73, 0x79, 0x6e, 0x2e, 0x6e, 0x6f, 0x68, 0x65, 0x61,
    0x70, 0x2e, 0x50, 0x6f, 0x69, 0x6e, 0x74, 0x52, 0x06, 0x6f, 0x72, 0x69, 0x67, 0x69, 0x6e, 0x62,
    0x06, 0x70, 0x72, 0x6f, 0x74, 0x6f, 0x33,
];

/// The room the encoded payload of a round takes, with headroom.
#[cfg(feature = "message-payload")]
const PAYLOAD_ROOM: usize = 64;

/// Two payloads of the catalog's first message under one schema, as a sending and a receiving
/// program hold them: one set by path and encoded, the other decoded and read back.
#[cfg(feature = "message-payload")]
struct MessagePayload {
    sending: wz_capi_pico::message_payload::zext_owned_message_payload_t,
    receiving: wz_capi_pico::message_payload::zext_owned_message_payload_t,
    serial: u64,
    /// The storage each payload keeps its values in, the program's: taken before the rounds and
    /// let go after both payloads are dropped.
    _storage: [Vec<u8>; 2],
}

/// The values and the bytes each payload of the `message-payload` family holds.
#[cfg(feature = "message-payload")]
const PAYLOAD_FIELDS: usize = 16;
#[cfg(feature = "message-payload")]
const PAYLOAD_BYTES: usize = 64;

#[cfg(feature = "message-payload")]
impl MessagePayload {
    /// Both payloads. The catalog and the schema are dropped once they are made: a payload keeps
    /// its key expression and holds its schema.
    unsafe fn new() -> Self {
        use wz_capi_pico::message_catalog::{
            zext_message_catalog_drop, zext_message_catalog_move, zext_message_catalog_new,
            zext_owned_message_catalog_t,
        };
        use wz_capi_pico::message_payload::{
            zext_owned_payload_schema_t, zext_payload_schema_drop,
            zext_payload_schema_from_descriptor_set, zext_payload_schema_move,
        };
        let text = std::ffi::CString::new(CATALOG).expect("no NUL in the catalog");
        let mut catalog: zext_owned_message_catalog_t = std::mem::zeroed();
        assert_eq!(
            zext_message_catalog_new(&mut catalog, text.as_ptr(), std::ptr::null_mut()),
            Z_OK,
            "the synthetic catalog reads"
        );
        let mut schema: zext_owned_payload_schema_t = std::mem::zeroed();
        assert_eq!(
            zext_payload_schema_from_descriptor_set(
                &mut schema,
                PAYLOAD_SET.as_ptr(),
                PAYLOAD_SET.len(),
                std::ptr::null_mut()
            ),
            Z_OK,
            "the synthetic schema reads"
        );
        let mut size = 0usize;
        assert_eq!(
            wz_capi_pico::message_payload::zext_message_payload_storage_size(
                PAYLOAD_FIELDS,
                PAYLOAD_BYTES,
                &mut size,
            ),
            Z_OK,
            "the payload's storage has a size"
        );
        let mut storage = [vec![0u8; size], vec![0u8; size]];
        let [sending_at, receiving_at] = &mut storage;
        let payload = Self {
            sending: Self::payload(&catalog, &schema, sending_at),
            receiving: Self::payload(&catalog, &schema, receiving_at),
            serial: 0,
            _storage: storage,
        };
        zext_payload_schema_drop(zext_payload_schema_move(&mut schema));
        zext_message_catalog_drop(zext_message_catalog_move(&mut catalog));
        payload
    }

    /// A payload of the catalog's first message, of type `syn.noheap.Pose`, keeping its values in
    /// `storage`, which outlives it.
    unsafe fn payload(
        catalog: &wz_capi_pico::message_catalog::zext_owned_message_catalog_t,
        schema: &wz_capi_pico::message_payload::zext_owned_payload_schema_t,
        storage: &mut [u8],
    ) -> wz_capi_pico::message_payload::zext_owned_message_payload_t {
        use wz_capi_pico::message_catalog::zext_message_catalog_loan;
        use wz_capi_pico::message_payload::{
            zext_message_payload_new, zext_message_payload_options_t, zext_owned_message_payload_t,
            zext_payload_schema_loan,
        };
        let options = zext_message_payload_options_t {
            struct_size: core::mem::size_of::<zext_message_payload_options_t>(),
            storage: storage.as_mut_ptr(),
            storage_len: storage.len(),
            fields: PAYLOAD_FIELDS,
            bytes: PAYLOAD_BYTES,
        };
        let mut payload: zext_owned_message_payload_t = std::mem::zeroed();
        assert_eq!(
            zext_message_payload_new(
                &mut payload,
                zext_message_catalog_loan(catalog),
                0,
                zext_payload_schema_loan(schema),
                c"syn.noheap.Pose".as_ptr(),
                &options,
                std::ptr::null_mut(),
            ),
            Z_OK,
            "a payload of the catalog's first message is made"
        );
        payload
    }

    /// Set two values by path, encode the payload, decode the bytes into the other and read the
    /// serial back.
    unsafe fn round(&mut self) {
        use wz_capi_pico::message_payload::{
            zext_message_payload_decode, zext_message_payload_encode,
            zext_message_payload_get_uint, zext_message_payload_loan_mut,
            zext_message_payload_set_int, zext_message_payload_set_uint,
        };
        self.serial += 1;
        let sending = zext_message_payload_loan_mut(&mut self.sending);
        assert_eq!(
            zext_message_payload_set_uint(
                sending,
                c"serial".as_ptr(),
                self.serial,
                std::ptr::null_mut()
            ),
            Z_OK
        );
        assert_eq!(
            zext_message_payload_set_int(sending, c"origin.x".as_ptr(), -3, std::ptr::null_mut()),
            Z_OK
        );
        let mut bytes = [0u8; PAYLOAD_ROOM];
        let mut written = 0usize;
        assert_eq!(
            zext_message_payload_encode(
                sending,
                bytes.as_mut_ptr(),
                bytes.len(),
                &mut written,
                std::ptr::null_mut()
            ),
            Z_OK,
            "the payload encodes into the room"
        );
        let receiving = zext_message_payload_loan_mut(&mut self.receiving);
        assert_eq!(
            zext_message_payload_decode(receiving, bytes.as_ptr(), written, std::ptr::null_mut()),
            Z_OK,
            "the bytes decode"
        );
        let mut serial = 0u64;
        assert_eq!(
            zext_message_payload_get_uint(
                receiving,
                c"serial".as_ptr(),
                &mut serial,
                std::ptr::null_mut()
            ),
            Z_OK
        );
        assert_eq!(serial, self.serial, "the serial set is the serial read");
    }

    unsafe fn drop_both(mut self) {
        use wz_capi_pico::message_payload::{zext_message_payload_drop, zext_message_payload_move};
        zext_message_payload_drop(zext_message_payload_move(&mut self.sending));
        zext_message_payload_drop(zext_message_payload_move(&mut self.receiving));
    }
}

/// The streams a supervisor's table has room for, and the bytes each keeps of its last payload.
#[cfg(feature = "e2e-supervision")]
const SUPERVISED_STREAMS: usize = 4;
#[cfg(feature = "e2e-supervision")]
const SUPERVISED_CELL: usize = 16;

/// A reception supervisor over the program's storage with one stream added, as a receiver of a
/// periodic message holds one: each round is a reception of the stream and a poll.
#[cfg(feature = "e2e-supervision")]
struct Supervision {
    supervisor: wz_capi_pico::stream_supervision::zext_owned_stream_supervisor_t,
    /// The table and the value cells, which the supervisor owns until it is dropped.
    slots: Vec<wz_capi_pico::stream_supervision::zext_stream_slot_t>,
    values: Vec<u8>,
    stream: u32,
}

#[cfg(feature = "e2e-supervision")]
impl Supervision {
    unsafe fn new() -> Self {
        use wz_capi_pico::stream_supervision::{
            zext_stream_slot_t, zext_stream_supervisor_add, zext_stream_supervisor_loan_mut,
            zext_stream_supervisor_new,
        };
        let mut supervision = Self {
            supervisor: std::mem::zeroed(),
            slots: vec![std::mem::zeroed::<zext_stream_slot_t>(); SUPERVISED_STREAMS],
            values: vec![0u8; SUPERVISED_STREAMS * SUPERVISED_CELL],
            stream: 0,
        };
        assert_eq!(
            zext_stream_supervisor_new(
                &mut supervision.supervisor,
                supervision.slots.as_mut_ptr(),
                supervision.slots.len(),
                supervision.values.as_mut_ptr(),
                SUPERVISED_CELL,
                0,
                std::ptr::null(),
            ),
            Z_OK,
            "the supervisor is made over the program's storage"
        );
        // A deadline far past a window, so a round's poll judges the stream and tells no loss.
        assert_eq!(
            zext_stream_supervisor_add(
                zext_stream_supervisor_loan_mut(&mut supervision.supervisor),
                1_000,
                2,
                1,
                false,
                &mut supervision.stream,
            ),
            Z_OK,
            "a stream is supervised"
        );
        supervision
    }

    /// Say the stream was received, with its payload, and poll.
    unsafe fn round(&self) {
        use wz_capi_pico::stream_supervision::{
            zext_stream_supervisor_loan, zext_stream_supervisor_poll,
            zext_stream_supervisor_received,
        };
        let supervisor = zext_stream_supervisor_loan(&self.supervisor);
        let payload = [0xC3u8; 8];
        assert_eq!(
            zext_stream_supervisor_received(
                supervisor,
                self.stream,
                payload.as_ptr(),
                payload.len()
            ),
            Z_OK,
            "a reception is recorded"
        );
        let mut told = usize::MAX;
        assert_eq!(zext_stream_supervisor_poll(supervisor, &mut told), Z_OK);
        assert_eq!(told, 0, "a stream received within its deadline is not lost");
    }

    unsafe fn drop_all(mut self) {
        use wz_capi_pico::stream_supervision::{
            zext_stream_supervisor_drop, zext_stream_supervisor_move,
        };
        zext_stream_supervisor_drop(zext_stream_supervisor_move(&mut self.supervisor));
        drop(self.slots);
        drop(self.values);
    }
}

/// A replay cache over a publisher of the dialling session on the key the listener hears.
#[cfg(feature = "replay-cache")]
struct Replay {
    publisher: z_owned_publisher_t,
    cache: wz_capi_pico::replay_publisher::zext_owned_replay_publisher_t,
    /// The cache's storage, which it holds until it is dropped.
    storage: Vec<u8>,
    time_ms: u64,
}

#[cfg(feature = "replay-cache")]
impl Replay {
    unsafe fn new(pair: &Pair) -> Self {
        use wz_capi_pico::replay_publisher::{
            zext_replay_publisher_new, zext_replay_publisher_storage_size, zext_replay_shape_t,
        };
        let ke = view(DATA_KEY);
        let mut publisher: z_owned_publisher_t = std::mem::zeroed();
        assert_eq!(
            z_declare_publisher(
                z_session_loan(pair.dialler()),
                &mut publisher,
                z_view_keyexpr_loan(&ke),
                &delivered_publisher_options(),
            ),
            Z_OK,
            "the replay cache's publisher is declared"
        );
        let shape = zext_replay_shape_t {
            struct_size: core::mem::size_of::<zext_replay_shape_t>(),
            frame_max: pipe_pair::PAYLOAD.len(),
            depth: 4,
            instances: 1,
        };
        let mut size = 0usize;
        assert_eq!(
            zext_replay_publisher_storage_size(&shape, &mut size),
            Z_OK,
            "a cache of {shape:?} has a size"
        );
        assert!(size > 0);
        let mut replay = Self {
            publisher,
            cache: std::mem::zeroed(),
            storage: vec![0u8; size],
            time_ms: 0,
        };
        assert_eq!(
            zext_replay_publisher_new(
                &mut replay.cache,
                z_session_loan(pair.dialler()),
                wz_capi_pico::z_publisher_loan(&replay.publisher),
                replay.storage.as_mut_ptr(),
                replay.storage.len(),
                &shape,
                std::ptr::null_mut(),
            ),
            Z_OK,
            "the replay cache is made"
        );
        replay
    }

    /// Record one frame in the ring and put it, and wait for the listener to hear it.
    unsafe fn round(&mut self, counts: &pipe_pair::Counts) {
        use wz_capi_pico::replay_publisher::{
            zext_replay_publisher_loan, zext_replay_publisher_put, ZEXT_REPLAY_SEND_PERIODIC,
        };
        let heard = counts.heard.load(Ordering::SeqCst);
        self.time_ms += 1;
        assert_eq!(
            zext_replay_publisher_put(
                zext_replay_publisher_loan(&self.cache),
                0,
                self.time_ms,
                pipe_pair::PAYLOAD.as_ptr(),
                pipe_pair::PAYLOAD.len(),
                ZEXT_REPLAY_SEND_PERIODIC,
                std::ptr::null_mut(),
            ),
            Z_OK,
            "a frame is recorded and put"
        );
        assert!(
            wait_for(WAIT_BOUND, || counts.heard.load(Ordering::SeqCst) > heard),
            "a replay cache's put did not cross within {WAIT_BOUND:?}"
        );
    }

    unsafe fn drop_all(mut self) {
        use wz_capi_pico::replay_publisher::{
            zext_replay_publisher_drop, zext_replay_publisher_move,
        };
        zext_replay_publisher_drop(zext_replay_publisher_move(&mut self.cache));
        z_undeclare_publisher(z_publisher_move(&mut self.publisher));
        drop(self.storage);
    }
}

/// The key the advanced publisher puts on and the advanced subscribers hear. Synthetic.
#[cfg(feature = "advanced")]
const ADVANCED_KEY: &CStr = c"noheap/advanced";

/// An advanced publisher of the dialling session with its cache on, and an advanced subscriber of
/// the listening session with its history on, both on `ADVANCED_KEY`: what a program of the
/// release profile's advanced plane holds.
#[cfg(feature = "advanced")]
struct Advanced {
    publisher: wz_capi_pico::advanced::ze_owned_advanced_publisher_t,
    subscriber: wz_capi_pico::advanced::ze_owned_advanced_subscriber_t,
}

#[cfg(feature = "advanced")]
impl Advanced {
    /// The publisher, with one sample in its cache that the subscriber heard, and the subscriber.
    unsafe fn new(pair: &Pair) -> Self {
        use wz_capi_pico::advanced::{
            ze_advanced_publisher_options_default, ze_advanced_publisher_options_t,
            ze_declare_advanced_publisher,
        };
        let ke = view(ADVANCED_KEY);
        let mut options: ze_advanced_publisher_options_t = std::mem::zeroed();
        ze_advanced_publisher_options_default(&mut options);
        options.publisher_options.congestion_control = CONGESTION_BLOCK;
        options.cache.is_enabled = true;
        options.cache.max_samples = 4;
        let mut publisher = std::mem::zeroed();
        assert_eq!(
            ze_declare_advanced_publisher(
                z_session_loan(pair.dialler()),
                &mut publisher,
                z_view_keyexpr_loan(&ke),
                &options,
            ),
            Z_OK,
            "the advanced publisher is declared"
        );
        let mut advanced = Self {
            publisher,
            subscriber: Self::subscriber(pair),
        };
        advanced.put_and_hear(&pair.counts);
        advanced
    }

    /// An advanced subscriber of the listening session on `ADVANCED_KEY`, its history on, which
    /// counts what it hears as the pair's subscriber does.
    unsafe fn subscriber(pair: &Pair) -> wz_capi_pico::advanced::ze_owned_advanced_subscriber_t {
        use wz_capi_pico::advanced::{
            ze_advanced_subscriber_options_default, ze_advanced_subscriber_options_t,
            ze_declare_advanced_subscriber,
        };
        let ke = view(ADVANCED_KEY);
        let mut options: ze_advanced_subscriber_options_t = std::mem::zeroed();
        ze_advanced_subscriber_options_default(&mut options);
        options.history.is_enabled = true;
        let mut closure = pipe_pair::sample_closure(&pair.counts);
        let mut subscriber = std::mem::zeroed();
        assert_eq!(
            ze_declare_advanced_subscriber(
                z_session_loan(pair.listener()),
                &mut subscriber,
                z_view_keyexpr_loan(&ke),
                wz_capi_pico::z_closure_sample_move(&mut closure),
                &mut options,
            ),
            Z_OK,
            "the advanced subscriber is declared"
        );
        subscriber
    }

    /// Put one sample through the advanced publisher, which its cache keeps, and wait for the
    /// advanced subscriber to hear it.
    unsafe fn put_and_hear(&mut self, counts: &pipe_pair::Counts) {
        use wz_capi_pico::advanced::{ze_advanced_publisher_loan, ze_advanced_publisher_put};
        let heard = counts.heard.load(Ordering::SeqCst);
        let mut bytes = payload();
        assert_eq!(
            ze_advanced_publisher_put(
                ze_advanced_publisher_loan(&self.publisher),
                z_bytes_move(&mut bytes),
                std::ptr::null_mut(),
            ),
            Z_OK,
            "an advanced put is taken"
        );
        assert!(
            wait_for(WAIT_BOUND, || counts.heard.load(Ordering::SeqCst) > heard),
            "an advanced put did not cross within {WAIT_BOUND:?}"
        );
    }

    /// Undeclare the advanced subscriber and declare its successor, whose history asks the
    /// publisher's cache, and wait for it to hear what the cache answers. One advanced subscriber
    /// stands on the session at a time, as zenoh-pico's own advanced publish and subscribe test
    /// holds one on a session.
    unsafe fn history(&mut self, pair: &Pair) {
        use wz_capi_pico::advanced::{
            ze_advanced_subscriber_move, ze_undeclare_advanced_subscriber,
        };
        assert_eq!(
            ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut self.subscriber)),
            Z_OK
        );
        let heard = pair.counts.heard.load(Ordering::SeqCst);
        self.subscriber = Self::subscriber(pair);
        assert!(
            wait_for(WAIT_BOUND, || pair.counts.heard.load(Ordering::SeqCst)
                > heard),
            "a history did not cross within {WAIT_BOUND:?}"
        );
    }

    unsafe fn drop_both(mut self) {
        use wz_capi_pico::advanced::{
            ze_advanced_publisher_move, ze_advanced_subscriber_move,
            ze_undeclare_advanced_publisher, ze_undeclare_advanced_subscriber,
        };
        assert_eq!(
            ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut self.subscriber)),
            Z_OK
        );
        assert_eq!(
            ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut self.publisher)),
            Z_OK
        );
    }
}

// ---------------------------------------------------------------------------------------------
// The rounds.

/// The options of a put a round waits to see heard: `CONGESTION_BLOCK`, a publication the session
/// is bound to deliver (`pipe_pair::put_delivered`).
unsafe fn delivered_put_options() -> z_put_options_t {
    let mut options: z_put_options_t = std::mem::zeroed();
    z_put_options_default(&mut options);
    options.congestion_control = CONGESTION_BLOCK;
    options
}

/// The options of a delete a round waits to see heard, as `delivered_put_options`.
unsafe fn delivered_delete_options() -> wz_capi_pico::z_delete_options_t {
    let mut options: wz_capi_pico::z_delete_options_t = std::mem::zeroed();
    wz_capi_pico::z_delete_options_default(&mut options);
    options.congestion_control = CONGESTION_BLOCK;
    options
}

/// The options of a publisher whose puts a round waits to see heard, as `delivered_put_options`.
unsafe fn delivered_publisher_options() -> wz_capi_pico::z_publisher_options_t {
    let mut options: wz_capi_pico::z_publisher_options_t = std::mem::zeroed();
    wz_capi_pico::z_publisher_options_default(&mut options);
    options.congestion_control = CONGESTION_BLOCK;
    options
}

/// The open pair and what the families beyond it hold.
struct Bench {
    pair: Pair,
    /// The payload of a put near the batch limit.
    batch: Vec<u8>,
    /// The dialling session's publisher on the key the listener hears, which a publisher's put
    /// goes through and a matching listener is declared on.
    publisher: z_owned_publisher_t,
    /// The dialling session's declaration of the prefix of the key the listener hears, and that
    /// key made from it, which keeps the declaration: a put on it names the declaration's id and
    /// the rest of the key, which the listener composes.
    composed: (z_owned_keyexpr_t, z_owned_keyexpr_t),
    /// The dialling session's querier on the key the listener's queryable answers.
    #[cfg(feature = "query")]
    querier: wz_capi_pico::z_owned_querier_t,
    /// The listening session's token, which a liveliness get finds.
    #[cfg(feature = "liveliness-get")]
    alive: wz_capi_pico::liveliness::z_owned_liveliness_token_t,
    #[cfg(all(feature = "e2e-sender", feature = "e2e-receiver"))]
    e2e: E2e,
    /// A sender and a receiver that keeps its streams per sender.
    #[cfg(all(feature = "e2e-sender", feature = "e2e-sender-demux"))]
    e2e_demux: E2e,
    #[cfg(feature = "e2e-supervision")]
    supervision: Supervision,
    #[cfg(all(
        feature = "instance-key",
        feature = "e2e-sender",
        feature = "e2e-receiver"
    ))]
    keyed: Keyed,
    #[cfg(feature = "message-payload")]
    message_payload: MessagePayload,
    #[cfg(feature = "replay-cache")]
    replay: Replay,
    #[cfg(feature = "advanced")]
    advanced: Advanced,
}

/// The counts the bench's sessions hold at once, past the few a session opens with: the listener's
/// subscriber, queryable and token on three keys, and the dialler's publisher, querier, composed
/// declarations and each round's own entity beside them. Each is at most the build's value, the
/// bound a statement is held to: a config only lowers what a session opens with.
unsafe fn bench_limits(config: &mut wz_capi_pico::z_owned_config_t) {
    assert_eq!(
        wz_capi_pico::zp_config_insert(
            wz_capi_pico::z_config_loan_mut(config),
            wz_capi_pico::config_limits::ZEXT_CONFIG_LIMITS_KEY,
            c"MAX_SUBSCRIPTIONS=4,MAX_QUERYABLES=4,MAX_PUBLISHERS=4,MAX_QUERIERS=2,\
              MAX_LOCAL_TOKENS=2,MAX_LIVELINESS_SUBSCRIPTIONS=2,MAX_MATCHING_LISTENERS=2,\
              MAX_PENDING_QUERIES=2,MAX_DECLARED_KEYEXPRS=16"
                .as_ptr()
        ),
        Z_OK,
        "the bench states the counts its sessions hold"
    );
}

/// What the bench's sessions are opened with: their counts (`bench_limits`) and, where the build
/// can state it, the policy under which the listener answers a liveliness get
/// (`listener_answers`).
unsafe fn bench_config(config: &mut wz_capi_pico::z_owned_config_t) {
    bench_limits(config);
    #[cfg(all(
        feature = "liveliness-get",
        feature = "interest-answer",
        feature = "config-policy"
    ))]
    assert_eq!(
        wz_capi_pico::config_policy::zext_config_set_policy(
            wz_capi_pico::z_config_loan_mut(config),
            c"interest-answer".as_ptr(),
            c"on".as_ptr()
        ),
        Z_OK,
        "the bench states that its sessions answer a peer's Interest"
    );
}

impl Bench {
    unsafe fn open() -> Self {
        let pair = Pair::open_shaped(true, bench_config);
        let batch_len =
            wz_session_core::caps::PICO_UNICAST_BATCH_BYTES.saturating_sub(BATCH_HEADROOM);
        assert!(batch_len > 0, "the build's batch leaves room for a payload");
        #[cfg(feature = "liveliness-get")]
        let alive = {
            use wz_capi_pico::liveliness::{
                z_liveliness_declare_token, z_owned_liveliness_token_t,
            };
            let ke = view(ALIVE);
            let mut token: z_owned_liveliness_token_t = std::mem::zeroed();
            assert_eq!(
                z_liveliness_declare_token(
                    z_session_loan(&pair.listener),
                    &mut token,
                    z_view_keyexpr_loan(&ke),
                    std::ptr::null(),
                ),
                Z_OK,
                "the listening session declares the token a liveliness get finds"
            );
            token
        };
        #[cfg(all(feature = "e2e-sender", feature = "e2e-receiver"))]
        let e2e = E2e::new();
        #[cfg(all(feature = "e2e-sender", feature = "e2e-sender-demux"))]
        let e2e_demux = E2e::sender_keyed();
        #[cfg(feature = "e2e-supervision")]
        let supervision = Supervision::new();
        #[cfg(all(
            feature = "instance-key",
            feature = "e2e-sender",
            feature = "e2e-receiver"
        ))]
        let keyed = Keyed::new();
        #[cfg(feature = "message-payload")]
        let message_payload = MessagePayload::new();
        #[cfg(feature = "replay-cache")]
        let replay = Replay::new(&pair);
        #[cfg(feature = "advanced")]
        let advanced = Advanced::new(&pair);
        let ke = view(DATA_KEY);
        let mut publisher: z_owned_publisher_t = std::mem::zeroed();
        assert_eq!(
            z_declare_publisher(
                z_session_loan(pair.dialler()),
                &mut publisher,
                z_view_keyexpr_loan(&ke),
                &delivered_publisher_options(),
            ),
            Z_OK,
            "the publisher a publisher's put goes through is declared"
        );
        let composed = composed_key(&pair);
        #[cfg(feature = "query")]
        let querier = {
            let ke = view(pipe_pair::ASK_KEY);
            let mut querier: wz_capi_pico::z_owned_querier_t = std::mem::zeroed();
            assert_eq!(
                wz_capi_pico::z_declare_querier(
                    z_session_loan(pair.dialler()),
                    &mut querier,
                    z_view_keyexpr_loan(&ke),
                    std::ptr::null_mut(),
                ),
                Z_OK,
                "the querier a querier's get goes through is declared"
            );
            querier
        };
        Self {
            pair,
            batch: vec![0x5A; batch_len],
            publisher,
            composed,
            #[cfg(feature = "query")]
            querier,
            #[cfg(feature = "liveliness-get")]
            alive,
            #[cfg(all(feature = "e2e-sender", feature = "e2e-receiver"))]
            e2e,
            #[cfg(all(feature = "e2e-sender", feature = "e2e-sender-demux"))]
            e2e_demux,
            #[cfg(feature = "e2e-supervision")]
            supervision,
            #[cfg(all(
                feature = "instance-key",
                feature = "e2e-sender",
                feature = "e2e-receiver"
            ))]
            keyed,
            #[cfg(feature = "message-payload")]
            message_payload,
            #[cfg(feature = "replay-cache")]
            replay,
            #[cfg(feature = "advanced")]
            advanced,
        }
    }

    /// Run one round of `round`, waited for to its end where its end can be seen.
    unsafe fn run(&mut self, round: Round) {
        match round {
            Round::Idle => std::thread::sleep(IDLE_SLICE),
            Round::PublisherDeclare => self.publisher_declare(),
            Round::PutSmall => {
                let mut bytes = payload();
                self.put_and_hear(&mut bytes);
            }
            Round::PutBatch => {
                let mut bytes: z_owned_bytes_t = std::mem::zeroed();
                assert_eq!(
                    z_bytes_copy_from_buf(&mut bytes, self.batch.as_ptr(), self.batch.len()),
                    Z_OK
                );
                self.put_and_hear(&mut bytes);
            }
            Round::Get => self.get_and_reply(),
            Round::GroupReceive
            | Round::SharedKeyIds
            | Round::LinkUdp
            | Round::TimeBaseAdvanced => {
                unreachable!("{round:?} runs on its own stage's pair")
            }
            Round::KeyexprDeclare => self.keyexpr_declare(),
            Round::LivelinessToken => {
                #[cfg(feature = "liveliness")]
                self.liveliness_token();
            }
            Round::LivelinessGet => {
                #[cfg(feature = "liveliness-get")]
                self.liveliness_get();
            }
            Round::E2e => {
                #[cfg(all(feature = "e2e-sender", feature = "e2e-receiver"))]
                self.e2e.round();
            }
            Round::Replay => {
                #[cfg(feature = "replay-cache")]
                self.replay.round(&self.pair.counts);
            }
            Round::ConfigDocument => {
                #[cfg(feature = "config-document")]
                config_document();
            }
            Round::SubscriberDeclare => self.subscriber_declare(),
            Round::QueryableDeclare => {
                #[cfg(feature = "queryable")]
                self.queryable_declare();
            }
            Round::MatchingListener => self.matching_listener(),
            Round::LivelinessSubscriber => {
                #[cfg(feature = "liveliness")]
                self.liveliness_subscriber();
            }
            Round::QuerierDeclare => {
                #[cfg(feature = "query")]
                self.querier_declare();
            }
            Round::QuerierGet => {
                #[cfg(feature = "query")]
                self.querier_get();
            }
            Round::ConfigClone => config_clone(),
            Round::PublisherPut => self.publisher_put(),
            Round::Delete => self.delete(),
            Round::PutEncoded => self.put_encoded(),
            Round::PutTimestamped => self.put_timestamped(),
            Round::PutComposed => self.put_composed(),
            Round::AdvancedPut => {
                #[cfg(feature = "advanced")]
                self.advanced.put_and_hear(&self.pair.counts);
            }
            Round::AdvancedHistory => {
                #[cfg(feature = "advanced")]
                self.advanced.history(&self.pair);
            }
            Round::TransportEventsListener => {
                #[cfg(feature = "connectivity")]
                self.transport_events_listener();
            }
            Round::DeclWatch => {
                #[cfg(any(
                    feature = "remote-declaration-watch",
                    feature = "declarations-synced-event"
                ))]
                self.decl_watch();
            }
            Round::E2eSenderDemux => {
                #[cfg(all(feature = "e2e-sender", feature = "e2e-sender-demux"))]
                self.e2e_demux.round();
            }
            Round::E2eSupervision => {
                #[cfg(feature = "e2e-supervision")]
                self.supervision.round();
            }
            Round::InstanceKey => {
                #[cfg(all(
                    feature = "instance-key",
                    feature = "e2e-sender",
                    feature = "e2e-receiver"
                ))]
                self.keyed.round();
            }
            Round::MessagePayload => {
                #[cfg(feature = "message-payload")]
                self.message_payload.round();
            }
        }
    }

    unsafe fn subscriber_declare(&self) {
        let mut closure = pipe_pair::sample_closure(&self.pair.counts);
        let mut subscriber: wz_capi_pico::z_owned_subscriber_t = std::mem::zeroed();
        assert_eq!(
            pipe_pair::declare_subscriber(
                self.pair.dialler(),
                DECLARED,
                &mut closure,
                &mut subscriber
            ),
            Z_OK,
            "a subscriber is declared"
        );
        assert_eq!(
            wz_capi_pico::z_undeclare_subscriber(wz_capi_pico::z_subscriber_move(&mut subscriber)),
            Z_OK,
            "a subscriber is undeclared"
        );
    }

    #[cfg(feature = "queryable")]
    unsafe fn queryable_declare(&self) {
        let mut closure = pipe_pair::query_closure(&self.pair.counts);
        let mut queryable: wz_capi_pico::z_owned_queryable_t = std::mem::zeroed();
        assert_eq!(
            pipe_pair::declare_queryable(
                self.pair.dialler(),
                DECLARED,
                &mut closure,
                &mut queryable
            ),
            Z_OK,
            "a queryable is declared"
        );
        assert_eq!(
            wz_capi_pico::z_undeclare_queryable(wz_capi_pico::z_queryable_move(&mut queryable)),
            Z_OK,
            "a queryable is undeclared"
        );
    }

    /// Declare a transport events listener on the dialling session and retract it: the
    /// connectivity door a program reaches after open.
    #[cfg(feature = "connectivity")]
    unsafe fn transport_events_listener(&self) {
        use wz_capi_pico::connectivity::{
            z_closure_transport_event, z_closure_transport_event_move,
            z_declare_transport_events_listener, z_owned_closure_transport_event_t,
            z_owned_transport_events_listener_t, z_transport_events_listener_move,
            z_undeclare_transport_events_listener,
        };
        let mut closure: z_owned_closure_transport_event_t = std::mem::zeroed();
        assert_eq!(
            z_closure_transport_event(
                &mut closure,
                None,
                Some(counted_drop),
                pipe_pair::context(&self.pair.counts),
            ),
            Z_OK
        );
        let mut listener: z_owned_transport_events_listener_t = std::mem::zeroed();
        assert_eq!(
            z_declare_transport_events_listener(
                z_session_loan(self.pair.dialler()),
                &mut listener,
                z_closure_transport_event_move(&mut closure),
                std::ptr::null(),
            ),
            Z_OK,
            "a transport events listener is declared"
        );
        assert_eq!(
            z_undeclare_transport_events_listener(z_transport_events_listener_move(&mut listener)),
            Z_OK,
            "a transport events listener is undeclared"
        );
    }

    /// Watch the dialling peer's subscribers from the listening session, have the dialling session
    /// declare one and retract it, each told to the watch, and drop the watch.
    #[cfg(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    unsafe fn decl_watch(&self) {
        use wz_capi_pico::closures::zext_moved_closure_declaration_event_t;
        use wz_capi_pico::closures::zext_owned_closure_declaration_event_t;
        use wz_capi_pico::decl_watch::{
            zext_declaration_listener_drop, zext_declaration_listener_move,
            zext_declare_declaration_listener, zext_owned_declaration_listener_t,
        };
        use wz_capi_pico::entity_kind::ZEXT_ENTITY_SUBSCRIBER;
        let declared = TOLD.declared.load(Ordering::SeqCst);
        let undeclared = TOLD.undeclared.load(Ordering::SeqCst);
        let dropped = TOLD.dropped.load(Ordering::SeqCst);
        let mut watch: zext_owned_declaration_listener_t = std::mem::zeroed();
        let mut told_closure = zext_moved_closure_declaration_event_t {
            _this: zext_owned_closure_declaration_event_t {
                context: told_context(),
                call: Some(on_told),
                drop: Some(told_drop),
            },
        };
        assert_eq!(
            zext_declare_declaration_listener(
                z_session_loan(self.pair.listener()),
                &mut watch,
                ZEXT_ENTITY_SUBSCRIBER,
                &mut told_closure,
                std::ptr::null(),
            ),
            Z_OK,
            "a declaration watch is declared"
        );
        let mut closure = pipe_pair::sample_closure(&self.pair.counts);
        let mut subscriber: wz_capi_pico::z_owned_subscriber_t = std::mem::zeroed();
        assert_eq!(
            pipe_pair::declare_subscriber(
                self.pair.dialler(),
                DECLARED,
                &mut closure,
                &mut subscriber
            ),
            Z_OK,
            "the watched peer declares a subscriber"
        );
        assert!(
            wait_for(WAIT_BOUND, || TOLD.declared.load(Ordering::SeqCst)
                > declared),
            "a declaration was not told to the watch within {WAIT_BOUND:?}"
        );
        assert_eq!(
            wz_capi_pico::z_undeclare_subscriber(wz_capi_pico::z_subscriber_move(&mut subscriber)),
            Z_OK,
            "the watched peer retracts its subscriber"
        );
        assert!(
            wait_for(WAIT_BOUND, || TOLD.undeclared.load(Ordering::SeqCst)
                > undeclared),
            "an undeclaration was not told to the watch within {WAIT_BOUND:?}"
        );
        zext_declaration_listener_drop(zext_declaration_listener_move(&mut watch));
        assert!(watch._handle.is_null(), "a dropped watch holds none");
        assert_eq!(
            TOLD.dropped.load(Ordering::SeqCst),
            dropped + 1,
            "a dropped watch has run the program's drop once"
        );
    }

    /// Declare a matching listener on the bench's publisher and retract it.
    unsafe fn matching_listener(&self) {
        use wz_capi_pico::matching::{
            z_closure_matching_status, z_closure_matching_status_move, z_matching_listener_move,
            z_owned_closure_matching_status_t, z_owned_matching_listener_t,
            z_publisher_declare_matching_listener, z_undeclare_matching_listener,
        };
        let mut closure: z_owned_closure_matching_status_t = std::mem::zeroed();
        assert_eq!(
            z_closure_matching_status(
                &mut closure,
                None,
                Some(counted_drop),
                pipe_pair::context(&self.pair.counts),
            ),
            Z_OK
        );
        let mut listener: z_owned_matching_listener_t = std::mem::zeroed();
        assert_eq!(
            z_publisher_declare_matching_listener(
                wz_capi_pico::z_publisher_loan(&self.publisher),
                &mut listener,
                z_closure_matching_status_move(&mut closure),
            ),
            Z_OK,
            "a matching listener is declared"
        );
        assert_eq!(
            z_undeclare_matching_listener(z_matching_listener_move(&mut listener)),
            Z_OK,
            "a matching listener is undeclared"
        );
    }

    #[cfg(feature = "liveliness")]
    unsafe fn liveliness_subscriber(&self) {
        use wz_capi_pico::liveliness::z_liveliness_declare_subscriber;
        let ke = view(DECLARED);
        let mut closure = pipe_pair::sample_closure(&self.pair.counts);
        let mut subscriber: wz_capi_pico::z_owned_subscriber_t = std::mem::zeroed();
        assert_eq!(
            z_liveliness_declare_subscriber(
                z_session_loan(self.pair.dialler()),
                &mut subscriber,
                z_view_keyexpr_loan(&ke),
                wz_capi_pico::z_closure_sample_move(&mut closure),
                std::ptr::null_mut(),
            ),
            Z_OK,
            "a liveliness subscriber is declared"
        );
        assert_eq!(
            wz_capi_pico::z_undeclare_subscriber(wz_capi_pico::z_subscriber_move(&mut subscriber)),
            Z_OK,
            "a liveliness subscriber is undeclared"
        );
    }

    #[cfg(feature = "query")]
    unsafe fn querier_declare(&self) {
        let ke = view(DECLARED);
        let mut querier: wz_capi_pico::z_owned_querier_t = std::mem::zeroed();
        assert_eq!(
            wz_capi_pico::z_declare_querier(
                z_session_loan(self.pair.dialler()),
                &mut querier,
                z_view_keyexpr_loan(&ke),
                std::ptr::null_mut(),
            ),
            Z_OK,
            "a querier is declared"
        );
        assert_eq!(
            wz_capi_pico::z_undeclare_querier(wz_capi_pico::z_querier_move(&mut querier)),
            Z_OK,
            "a querier is undeclared"
        );
    }

    /// Ask the listener's queryable through the bench's querier and wait for the get's end.
    #[cfg(feature = "query")]
    unsafe fn querier_get(&self) {
        let counts = &self.pair.counts;
        let replies = counts.replies.load(Ordering::SeqCst);
        let over = counts.gets_over.load(Ordering::SeqCst);
        let mut closure = reply_closure(counts);
        assert_eq!(
            wz_capi_pico::z_querier_get(
                wz_capi_pico::z_querier_loan(&self.querier),
                std::ptr::null(),
                wz_capi_pico::z_closure_reply_move(&mut closure),
                std::ptr::null_mut(),
            ),
            Z_OK,
            "a querier's get is taken"
        );
        assert!(
            wait_for(WAIT_BOUND, || counts.gets_over.load(Ordering::SeqCst)
                > over),
            "a querier's get did not end within {WAIT_BOUND:?}"
        );
        assert!(
            counts.replies.load(Ordering::SeqCst) > replies,
            "a querier's get between open sessions is answered"
        );
    }

    /// Put through the bench's publisher and wait for the listener to hear it.
    unsafe fn publisher_put(&self) {
        let counts = &self.pair.counts;
        let heard = counts.heard.load(Ordering::SeqCst);
        let mut bytes = payload();
        assert_eq!(
            wz_capi_pico::z_publisher_put(
                wz_capi_pico::z_publisher_loan(&self.publisher),
                wz_capi_pico::z_bytes_move(&mut bytes),
                std::ptr::null(),
            ),
            Z_OK,
            "a publisher's put is taken"
        );
        assert!(
            wait_for(WAIT_BOUND, || counts.heard.load(Ordering::SeqCst) > heard),
            "a publisher's put did not cross within {WAIT_BOUND:?}"
        );
    }

    /// Put from the dialler with an encoding that carries a schema, the encoding made for the put as
    /// a program makes one, and wait for the listener to hear it.
    unsafe fn put_encoded(&self) {
        let counts = &self.pair.counts;
        let heard = counts.heard.load(Ordering::SeqCst);
        let mut encoding: z_owned_encoding_t = std::mem::zeroed();
        assert_eq!(
            z_encoding_from_str(&mut encoding, ENCODED.as_ptr()),
            Z_OK,
            "an encoding with a schema is made"
        );
        let mut options = delivered_put_options();
        options.encoding = z_encoding_move(&mut encoding).cast();
        let mut bytes = payload();
        let ke = view(DATA_KEY);
        assert_eq!(
            z_put(
                z_session_loan(self.pair.dialler()),
                z_view_keyexpr_loan(&ke),
                z_bytes_move(&mut bytes),
                &options,
            ),
            Z_OK,
            "a put with an encoding is taken"
        );
        assert!(
            wait_for(WAIT_BOUND, || counts.heard.load(Ordering::SeqCst) > heard),
            "a put with an encoding did not cross within {WAIT_BOUND:?}"
        );
    }

    /// Put from the dialler with a timestamp the program minted from the session's clock, as a
    /// program stamps its own samples, and wait for the listener to hear it.
    unsafe fn put_timestamped(&self) {
        let counts = &self.pair.counts;
        let heard = counts.heard.load(Ordering::SeqCst);
        let session = z_session_loan(self.pair.dialler());
        let mut stamp: z_timestamp_t = std::mem::zeroed();
        assert_eq!(
            z_timestamp_new(&mut stamp, session),
            Z_OK,
            "a timestamp is minted from the session's clock"
        );
        let mut options = delivered_put_options();
        options.timestamp = &mut stamp;
        let mut bytes = payload();
        let ke = view(DATA_KEY);
        assert_eq!(
            z_put(
                session,
                z_view_keyexpr_loan(&ke),
                z_bytes_move(&mut bytes),
                &options,
            ),
            Z_OK,
            "a put with a timestamp is taken"
        );
        assert!(
            wait_for(WAIT_BOUND, || counts.heard.load(Ordering::SeqCst) > heard),
            "a put with a timestamp did not cross within {WAIT_BOUND:?}"
        );
    }

    /// Put from the dialler on the key it names by its declaration of a prefix and the rest, and
    /// wait for the listener to hear it.
    unsafe fn put_composed(&self) {
        let counts = &self.pair.counts;
        let heard = counts.heard.load(Ordering::SeqCst);
        let mut bytes = payload();
        assert_eq!(
            z_put(
                z_session_loan(self.pair.dialler()),
                wz_capi_pico::z_keyexpr_loan(&self.composed.1),
                z_bytes_move(&mut bytes),
                &delivered_put_options(),
            ),
            Z_OK,
            "a put on a key made from a declaration is taken"
        );
        assert!(
            wait_for(WAIT_BOUND, || counts.heard.load(Ordering::SeqCst) > heard),
            "a put on a key made from a declaration did not cross within {WAIT_BOUND:?}"
        );
    }

    /// Delete on the key the listener hears and wait for it to hear the delete.
    unsafe fn delete(&self) {
        let counts = &self.pair.counts;
        let heard = counts.heard.load(Ordering::SeqCst);
        let ke = view(DATA_KEY);
        assert_eq!(
            wz_capi_pico::z_delete(
                z_session_loan(self.pair.dialler()),
                z_view_keyexpr_loan(&ke),
                &delivered_delete_options(),
            ),
            Z_OK,
            "a delete is taken"
        );
        assert!(
            wait_for(WAIT_BOUND, || counts.heard.load(Ordering::SeqCst) > heard),
            "a delete did not cross within {WAIT_BOUND:?}"
        );
    }

    /// Declare a publisher and undeclare it, on the listening session: the dialler holds the
    /// publishers the other families go through, as many as its limits hold (`MAX_PUBLISHERS`), and
    /// the one this family declares would be past them.
    unsafe fn publisher_declare(&self) {
        let ke = view(DATA_KEY);
        let mut publisher: z_owned_publisher_t = std::mem::zeroed();
        assert_eq!(
            z_declare_publisher(
                z_session_loan(self.pair.listener()),
                &mut publisher,
                z_view_keyexpr_loan(&ke),
                std::ptr::null(),
            ),
            Z_OK,
            "a publisher is declared"
        );
        z_undeclare_publisher(z_publisher_move(&mut publisher));
    }

    /// Put `bytes` from the dialler and wait for the listener to hear it.
    unsafe fn put_and_hear(&self, bytes: &mut z_owned_bytes_t) {
        let counts = &self.pair.counts;
        let heard = counts.heard.load(Ordering::SeqCst);
        assert_eq!(
            put_delivered(self.pair.dialler(), bytes),
            Z_OK,
            "a put is taken"
        );
        assert!(
            wait_for(WAIT_BOUND, || counts.heard.load(Ordering::SeqCst) > heard),
            "a put did not cross within {WAIT_BOUND:?}"
        );
    }

    /// Ask the listener's queryable from the dialler and wait for the answer and the get's end.
    unsafe fn get_and_reply(&self) {
        let counts = &self.pair.counts;
        let replies = counts.replies.load(Ordering::SeqCst);
        let over = counts.gets_over.load(Ordering::SeqCst);
        let mut closure = reply_closure(counts);
        assert_eq!(
            get(self.pair.dialler(), &mut closure),
            Z_OK,
            "a get is taken"
        );
        assert!(
            wait_for(WAIT_BOUND, || counts.gets_over.load(Ordering::SeqCst)
                > over),
            "a get did not end within {WAIT_BOUND:?}"
        );
        assert!(
            counts.replies.load(Ordering::SeqCst) > replies,
            "a get between open sessions is answered"
        );
    }

    unsafe fn keyexpr_declare(&self) {
        let ke = view(DECLARED);
        let session = z_session_loan(self.pair.dialler());
        let mut declared: z_owned_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_declare_keyexpr(session, &mut declared, z_view_keyexpr_loan(&ke)),
            Z_OK,
            "a key expression is declared"
        );
        assert_eq!(
            z_undeclare_keyexpr(session, z_keyexpr_move(&mut declared)),
            Z_OK,
            "a key expression is undeclared"
        );
    }

    #[cfg(feature = "liveliness")]
    unsafe fn liveliness_token(&self) {
        use wz_capi_pico::liveliness::{
            z_liveliness_declare_token, z_liveliness_token_move, z_liveliness_undeclare_token,
            z_owned_liveliness_token_t,
        };
        let ke = view(DECLARED);
        let mut token: z_owned_liveliness_token_t = std::mem::zeroed();
        assert_eq!(
            z_liveliness_declare_token(
                z_session_loan(self.pair.dialler()),
                &mut token,
                z_view_keyexpr_loan(&ke),
                std::ptr::null(),
            ),
            Z_OK,
            "a liveliness token is declared"
        );
        assert_eq!(
            z_liveliness_undeclare_token(z_liveliness_token_move(&mut token)),
            Z_OK,
            "a liveliness token is undeclared"
        );
    }

    #[cfg(feature = "liveliness-get")]
    unsafe fn liveliness_get(&self) {
        use wz_capi_pico::liveliness::{
            z_liveliness_get, z_liveliness_get_options_default, z_liveliness_get_options_t,
        };
        let counts = &self.pair.counts;
        let replies = counts.replies.load(Ordering::SeqCst);
        let over = counts.gets_over.load(Ordering::SeqCst);
        let ke = view(ALIVE);
        let mut closure = reply_closure(counts);
        let mut options: z_liveliness_get_options_t = std::mem::zeroed();
        assert_eq!(z_liveliness_get_options_default(&mut options), Z_OK);
        let answers = listener_answers();
        options.timeout_ms = if answers {
            pipe_pair::GET_TIMEOUT_MS
        } else {
            UNANSWERED_GET_TIMEOUT_MS
        };
        assert_eq!(
            z_liveliness_get(
                z_session_loan(self.pair.dialler()),
                z_view_keyexpr_loan(&ke),
                wz_capi_pico::z_closure_reply_move(&mut closure),
                &mut options,
            ),
            Z_OK,
            "a liveliness get is taken"
        );
        assert!(
            wait_for(WAIT_BOUND, || counts.gets_over.load(Ordering::SeqCst)
                > over),
            "a liveliness get did not end within {WAIT_BOUND:?}"
        );
        let found = counts.replies.load(Ordering::SeqCst) > replies;
        if answers {
            assert!(
                found,
                "a liveliness get finds the listening session's token"
            );
        } else {
            assert!(
                !found,
                "a session that answers no peer's Interest gives a liveliness get no token"
            );
        }
    }

    /// Undo what `open` set up, then close the pair: whether every closure was dropped and both
    /// transports were let go.
    unsafe fn close(self) -> (bool, bool) {
        #[cfg(feature = "liveliness-get")]
        {
            use wz_capi_pico::liveliness::{z_liveliness_token_move, z_liveliness_undeclare_token};
            let mut alive = self.alive;
            assert_eq!(
                z_liveliness_undeclare_token(z_liveliness_token_move(&mut alive)),
                Z_OK
            );
        }
        #[cfg(all(feature = "e2e-sender", feature = "e2e-receiver"))]
        self.e2e.drop_both();
        #[cfg(all(feature = "e2e-sender", feature = "e2e-sender-demux"))]
        self.e2e_demux.drop_both();
        #[cfg(feature = "e2e-supervision")]
        self.supervision.drop_all();
        #[cfg(all(
            feature = "instance-key",
            feature = "e2e-sender",
            feature = "e2e-receiver"
        ))]
        self.keyed.drop_all();
        #[cfg(feature = "message-payload")]
        self.message_payload.drop_both();
        #[cfg(feature = "replay-cache")]
        self.replay.drop_all();
        #[cfg(feature = "advanced")]
        self.advanced.drop_both();
        #[cfg(feature = "query")]
        {
            let mut querier = self.querier;
            assert_eq!(
                wz_capi_pico::z_undeclare_querier(wz_capi_pico::z_querier_move(&mut querier)),
                Z_OK
            );
        }
        let mut publisher = self.publisher;
        assert_eq!(
            z_undeclare_publisher(z_publisher_move(&mut publisher)),
            Z_OK
        );
        let (mut prefix, mut composed) = self.composed;
        wz_capi_pico::z_keyexpr_drop(z_keyexpr_move(&mut composed));
        assert_eq!(
            z_undeclare_keyexpr(
                z_session_loan(self.pair.dialler()),
                z_keyexpr_move(&mut prefix)
            ),
            Z_OK
        );
        self.pair.close()
    }
}

/// What the `decl-watch` family's watch was told of a subscriber on `DECLARED`, and the drops of
/// its context. A static, so that the callback reads and writes it with no allocation.
#[cfg(any(
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
))]
struct Told {
    /// The declarations of a subscriber on `DECLARED` told.
    declared: AtomicUsize,
    /// The id the last of them was declared under, which its undeclaration names again.
    id: std::sync::atomic::AtomicU64,
    /// The undeclarations of that id told.
    undeclared: AtomicUsize,
    /// The drops the library ran of the watch's context.
    dropped: AtomicUsize,
}

#[cfg(any(
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
))]
static TOLD: Told = Told {
    declared: AtomicUsize::new(0),
    id: std::sync::atomic::AtomicU64::new(u64::MAX),
    undeclared: AtomicUsize::new(0),
    dropped: AtomicUsize::new(0),
};

/// The context a declaration watch is handed: `TOLD`, which outlives every watch.
#[cfg(any(
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
))]
fn told_context() -> *mut std::ffi::c_void {
    std::ptr::from_ref(&TOLD)
        .cast_mut()
        .cast::<std::ffi::c_void>()
}

/// Count a declaration of a subscriber on `DECLARED` and the undeclaration of its id; the other
/// entities the watched peer holds are told too and not counted.
#[cfg(any(
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
))]
unsafe extern "C" fn on_told(
    event: *const wz_capi_pico::closures::zext_declaration_event_t,
    context: *mut std::ffi::c_void,
) {
    use wz_capi_pico::decl_watch::{
        zext_declaration_event_t, ZEXT_DECLARATION_DECLARED, ZEXT_DECLARATION_UNDECLARED,
    };
    let told = &*(context as *const Told);
    let event = &*event.cast::<zext_declaration_event_t>();
    match event.kind {
        ZEXT_DECLARATION_DECLARED if !event.keyexpr.is_null() => {
            let key = std::slice::from_raw_parts(event.keyexpr.cast::<u8>(), event.keyexpr_len);
            if key == DECLARED.to_bytes() {
                told.id.store(event.id, Ordering::SeqCst);
                told.declared.fetch_add(1, Ordering::SeqCst);
            }
        }
        ZEXT_DECLARATION_UNDECLARED if event.id == told.id.load(Ordering::SeqCst) => {
            told.undeclared.fetch_add(1, Ordering::SeqCst);
        }
        _ => {}
    }
}

/// The drop of a declaration watch's context, counted.
#[cfg(any(
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
))]
unsafe extern "C" fn told_drop(context: *mut std::ffi::c_void) {
    (*(context as *const Told))
        .dropped
        .fetch_add(1, Ordering::SeqCst);
}

/// The drop of a closure whose context is a [`pipe_pair::context`]: counted, as the pair's own
/// closures count theirs, so the close sees every closure the library was handed dropped.
unsafe extern "C" fn counted_drop(context: *mut std::ffi::c_void) {
    let counts = std::sync::Arc::from_raw(context as *const pipe_pair::Counts);
    counts.dropped.fetch_add(1, Ordering::SeqCst);
}

/// Make a config and a copy of it, and drop both, as a program does before it opens another
/// session.
unsafe fn config_clone() {
    use wz_capi_pico::{
        z_config_clone, z_config_default, z_config_drop, z_config_loan, z_config_move,
        z_owned_config_t,
    };
    let mut config: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut config), Z_OK);
    let mut copy: z_owned_config_t = std::mem::zeroed();
    assert_eq!(
        z_config_clone(&mut copy, z_config_loan(&config)),
        Z_OK,
        "the config is copied"
    );
    z_config_drop(z_config_move(&mut copy));
    z_config_drop(z_config_move(&mut config));
}

/// A document the zenoh-c ABI reads too, of which this ABI reads the `zext` member. Synthetic.
#[cfg(feature = "config-document")]
const DOCUMENT: &CStr = c"{ mode: \"peer\" }";

/// Make a config and hand it the document, as a program does before it opens another session.
#[cfg(feature = "config-document")]
unsafe fn config_document() {
    use wz_capi_pico::config_policy::zext_config_apply_document;
    use wz_capi_pico::{
        z_config_default, z_config_drop, z_config_loan_mut, z_config_move, z_owned_config_t,
    };
    let mut config: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut config), Z_OK);
    assert_eq!(
        zext_config_apply_document(z_config_loan_mut(&mut config), DOCUMENT.as_ptr()),
        Z_OK,
        "the document is taken"
    );
    z_config_drop(z_config_move(&mut config));
}

/// The open session pair a stage's rounds call through.
///
/// The measured build is the release profile merged onto zenoh-pico's defconfig, which turns on
/// `WZ_LIMITS_ZENOH_PICO`; that switch states only zenoh-pico's own bounds and leaves
/// `HELD_SESSIONS` at the build's value, while an MCU image of the pico C ABI states two
/// (`deploy/zephyr-capi-pico/prj.conf`), so a stage holds no more than one pair open. Each pair a
/// family needs is opened only after the one before it is closed, and its windows open only once
/// it is open and its route is made, so what one pair's open or close leaves running is never
/// counted in another pair's rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// Two sessions over the program's pipe, and every capability set up beside them.
    Pipe,
    /// Two members of one group over the program's transport.
    Group,
    /// Two sessions over the program's pipe that hold one dictionary of key ids and name their
    /// keys by it.
    SharedKeyIds,
    /// Two sessions over the host's UDP sockets on the loopback.
    Udp,
    /// Two sessions over the program's pipe whose timers run on a time base the program supplies.
    TimeBase,
}

impl Stage {
    /// Every stage, in the order its pair is opened.
    const ALL: [Stage; 5] = [
        Stage::Pipe,
        Stage::Group,
        Stage::SharedKeyIds,
        Stage::Udp,
        Stage::TimeBase,
    ];

    /// The stage's pair, open; `None` in a build without the stage's capability, whose rounds are
    /// then all unbuilt.
    unsafe fn open(self) -> Option<Open> {
        match self {
            Stage::Pipe => Some(Open::Pipe(Box::new(Bench::open()))),
            Stage::Group => {
                #[cfg(feature = "multicast-transport")]
                {
                    Some(Open::Group(GroupPair::open()))
                }
                #[cfg(not(feature = "multicast-transport"))]
                {
                    None
                }
            }
            Stage::SharedKeyIds => {
                #[cfg(feature = "shared-key-ids")]
                {
                    Some(Open::SharedKeyIds(Pair::open_shaped(true, state_key_ids)))
                }
                #[cfg(not(feature = "shared-key-ids"))]
                {
                    None
                }
            }
            Stage::Udp => {
                #[cfg(all(feature = "link-udp", feature = "udp-listen"))]
                {
                    Some(Open::Udp(UdpPair::open()))
                }
                #[cfg(not(all(feature = "link-udp", feature = "udp-listen")))]
                {
                    None
                }
            }
            Stage::TimeBase => {
                #[cfg(feature = "time-base")]
                {
                    Some(Open::TimeBase(TimeBasePair::open()))
                }
                #[cfg(not(feature = "time-base"))]
                {
                    None
                }
            }
        }
    }
}

/// A stage's pair, open.
enum Open {
    /// Boxed, being several times the size of the other pairs. The box is made as the stage opens,
    /// before any of its windows does, so no reading counts it.
    Pipe(Box<Bench>),
    #[cfg(feature = "multicast-transport")]
    Group(GroupPair),
    #[cfg(feature = "shared-key-ids")]
    SharedKeyIds(Pair),
    #[cfg(all(feature = "link-udp", feature = "udp-listen"))]
    Udp(UdpPair),
    #[cfg(feature = "time-base")]
    TimeBase(TimeBasePair),
}

impl Open {
    /// Run one round of `round`, which is a round of this pair's stage.
    unsafe fn run(&mut self, round: Round) {
        match self {
            Open::Pipe(bench) => bench.run(round),
            #[cfg(feature = "multicast-transport")]
            Open::Group(group) => group_put_and_hear(group),
            #[cfg(feature = "shared-key-ids")]
            Open::SharedKeyIds(pair) => pair_put_and_hear(pair),
            #[cfg(all(feature = "link-udp", feature = "udp-listen"))]
            Open::Udp(pair) => pair.put_and_hear(),
            #[cfg(feature = "time-base")]
            Open::TimeBase(pair) => pair.advance(),
        }
    }

    /// Close the pair: whether every closure the library was handed is dropped, and whether the
    /// transports the pair let go were dropped.
    unsafe fn close(self) -> (bool, bool) {
        match self {
            Open::Pipe(bench) => bench.close(),
            #[cfg(feature = "multicast-transport")]
            Open::Group(group) => {
                let counts = std::sync::Arc::clone(&group.counts);
                drop(group);
                // The group's transports are released by its drop, which counts none.
                (closures_dropped(&counts), true)
            }
            #[cfg(feature = "shared-key-ids")]
            Open::SharedKeyIds(pair) => pair.close(),
            #[cfg(all(feature = "link-udp", feature = "udp-listen"))]
            Open::Udp(pair) => pair.close(),
            #[cfg(feature = "time-base")]
            Open::TimeBase(pair) => pair.close(),
        }
    }
}

/// Whether every closure made with a context of `counts` was dropped within the bound.
#[cfg(any(
    feature = "multicast-transport",
    all(feature = "link-udp", feature = "udp-listen")
))]
fn closures_dropped(counts: &pipe_pair::Counts) -> bool {
    wait_for(WAIT_BOUND, || {
        counts.made.load(Ordering::SeqCst) == counts.dropped.load(Ordering::SeqCst)
    })
}

/// Put on the group from its sending member and wait until the receiving member's subscriber hears
/// it: the round's control, so a round that heard nothing fails whatever it allocated.
#[cfg(feature = "multicast-transport")]
unsafe fn group_put_and_hear(group: &GroupPair) {
    let counts = &group.counts;
    let heard = counts.heard.load(Ordering::SeqCst);
    let mut bytes = payload();
    assert_eq!(
        put_delivered(group.sender(), &mut bytes),
        Z_OK,
        "a put on the group is taken"
    );
    assert!(
        wait_for(WAIT_BOUND, || counts.heard.load(Ordering::SeqCst) > heard),
        "a put on the group was not heard within {WAIT_BOUND:?}"
    );
}

/// The id every node of the shared pair's deployment names `DATA_KEY` by. Synthetic.
#[cfg(feature = "shared-key-ids")]
const SHARED_ID: u16 = 40;

/// Hand a config of the shared pair the dictionary and state the pipe's endpoint `shared`, so
/// what either session sends over it names `DATA_KEY` by its id, with no declaration first.
#[cfg(feature = "shared-key-ids")]
unsafe fn state_key_ids(config: &mut wz_capi_pico::z_owned_config_t) {
    use wz_capi_pico::key_ids::{zext_config_set_key_ids, zext_config_set_key_wire_form};
    let ids = [SHARED_ID];
    let keys = [DATA_KEY.as_ptr()];
    assert_eq!(
        zext_config_set_key_ids(
            wz_capi_pico::z_config_loan_mut(config),
            ids.as_ptr(),
            keys.as_ptr(),
            ids.len()
        ),
        Z_OK,
        "the config holds the dictionary"
    );
    assert_eq!(
        zext_config_set_key_wire_form(
            wz_capi_pico::z_config_loan_mut(config),
            pipe_pair::LISTEN.as_ptr(),
            c"shared".as_ptr()
        ),
        Z_OK,
        "the pipe's endpoint names its keys by the dictionary"
    );
}

/// Put from `pair`'s dialler on the key its listener hears and wait for the listener to hear it.
#[cfg(feature = "shared-key-ids")]
unsafe fn pair_put_and_hear(pair: &Pair) {
    let counts = &pair.counts;
    let heard = counts.heard.load(Ordering::SeqCst);
    let mut bytes = payload();
    assert_eq!(
        put_delivered(pair.dialler(), &mut bytes),
        Z_OK,
        "a put is taken"
    );
    assert!(
        wait_for(WAIT_BOUND, || counts.heard.load(Ordering::SeqCst) > heard),
        "a put did not cross within {WAIT_BOUND:?}"
    );
}

/// Two sessions over the host's UDP sockets on the loopback, the listening one's subscriber counting
/// what it hears: a unicast UDP link carried by the system's sockets, where the pipe pair's links
/// are the program's transport.
#[cfg(all(feature = "link-udp", feature = "udp-listen"))]
struct UdpPair {
    counts: std::sync::Arc<pipe_pair::Counts>,
    listener: wz_capi_pico::z_owned_session_t,
    subscriber: wz_capi_pico::z_owned_subscriber_t,
    dialler: wz_capi_pico::z_owned_session_t,
}

#[cfg(all(feature = "link-udp", feature = "udp-listen"))]
impl UdpPair {
    /// The listener on a free loopback port, its subscriber declared, and the dialler, opened
    /// until a put of the dialler's is heard: the route is made before any round.
    unsafe fn open() -> Self {
        let endpoint = std::ffi::CString::new(format!(
            "udp/127.0.0.1:{}",
            wz_runtime_tokio_test_support::free_port()
        ))
        .expect("no NUL in an endpoint");
        let counts = std::sync::Arc::new(pipe_pair::Counts::default());
        let listener = Self::session(wz_capi_pico::Z_CONFIG_LISTEN_KEY, &endpoint);
        let mut closure = pipe_pair::sample_closure(&counts);
        let mut subscriber: wz_capi_pico::z_owned_subscriber_t = std::mem::zeroed();
        assert_eq!(
            pipe_pair::declare_subscriber(&listener, DATA_KEY, &mut closure, &mut subscriber),
            Z_OK,
            "the listener over UDP declares its subscriber"
        );
        let dialler = Self::session(wz_capi_pico::Z_CONFIG_CONNECT_KEY, &endpoint);
        let pair = Self {
            counts,
            listener,
            subscriber,
            dialler,
        };
        let deadline = std::time::Instant::now() + WAIT_BOUND;
        let heard = pair.counts.heard.load(Ordering::SeqCst);
        while pair.counts.heard.load(Ordering::SeqCst) == heard {
            assert!(
                std::time::Instant::now() < deadline,
                "no put crossed the UDP link within {WAIT_BOUND:?}"
            );
            let mut bytes = payload();
            let _ = put(&pair.dialler, &mut bytes);
            std::thread::sleep(Duration::from_millis(10));
        }
        pair
    }

    /// A session whose config states `endpoint` under `key` and nothing else.
    unsafe fn session(key: u8, endpoint: &CStr) -> wz_capi_pico::z_owned_session_t {
        use wz_capi_pico::{
            z_config_default, z_config_loan_mut, z_config_move, z_open, z_owned_config_t,
            z_owned_session_t, zp_config_insert,
        };
        let mut config: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut config), Z_OK);
        assert_eq!(
            zp_config_insert(z_config_loan_mut(&mut config), key, endpoint.as_ptr()),
            Z_OK
        );
        let mut session: z_owned_session_t = std::mem::zeroed();
        assert_eq!(
            z_open(&mut session, z_config_move(&mut config), std::ptr::null()),
            Z_OK,
            "a session opens over UDP on {endpoint:?}"
        );
        session
    }

    /// Put from the dialler and wait for the listener to hear it.
    unsafe fn put_and_hear(&self) {
        let counts = &self.counts;
        let heard = counts.heard.load(Ordering::SeqCst);
        let mut bytes = payload();
        assert_eq!(
            put_delivered(&self.dialler, &mut bytes),
            Z_OK,
            "a put is taken"
        );
        assert!(
            wait_for(WAIT_BOUND, || counts.heard.load(Ordering::SeqCst) > heard),
            "a put over UDP did not cross within {WAIT_BOUND:?}"
        );
    }

    /// Close both sessions: whether every closure was dropped. The sockets are the system's, so
    /// no transport of the program's is let go.
    unsafe fn close(self) -> (bool, bool) {
        let Self {
            counts,
            listener,
            mut subscriber,
            dialler,
        } = self;
        pipe_pair::close(dialler);
        wz_capi_pico::z_undeclare_subscriber(wz_capi_pico::z_subscriber_move(&mut subscriber));
        pipe_pair::close(listener);
        (closures_dropped(&counts), true)
    }
}

/// The program's time the time base pair's sessions run on, in nanoseconds: it moves only when a
/// round of the `time-base-advanced` family moves it.
#[cfg(feature = "time-base")]
static PROGRAM_NS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// How far a round moves the program's time: far short of every deadline of the sessions (their
/// lease, their keep-alive), so a round is the word alone and the read tasks' turns it wakes.
#[cfg(feature = "time-base")]
const PROGRAM_STEP_NS: u64 = 1_000;

/// The time base the time base pair's configs are given while the pair opens; null otherwise.
#[cfg(feature = "time-base")]
static PAIR_TIME_BASE: std::sync::atomic::AtomicPtr<
    wz_capi_pico::time_base::zext_owned_time_base_t,
> = std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());

/// The program's read of its time.
#[cfg(feature = "time-base")]
unsafe extern "C" fn program_now_ns(_context: *mut std::ffi::c_void) -> u64 {
    PROGRAM_NS.load(Ordering::SeqCst)
}

/// Hand a config of the time base pair the time base the pair holds.
#[cfg(feature = "time-base")]
unsafe fn on_the_pairs_time_base(config: &mut wz_capi_pico::z_owned_config_t) {
    use wz_capi_pico::time_base::{zext_config_set_time_base, zext_time_base_loan};
    let time_base = PAIR_TIME_BASE.load(Ordering::SeqCst);
    assert!(!time_base.is_null(), "the pair's time base is made first");
    assert_eq!(
        zext_config_set_time_base(
            wz_capi_pico::z_config_loan_mut(config),
            zext_time_base_loan(time_base)
        ),
        Z_OK,
        "the config takes the time base"
    );
}

/// Two sessions over the program's pipe whose configs name one time base the program supplies, so
/// each holds a watch of it, and the time base itself.
#[cfg(feature = "time-base")]
struct TimeBasePair {
    pair: Pair,
    time_base: Box<wz_capi_pico::time_base::zext_owned_time_base_t>,
}

#[cfg(feature = "time-base")]
impl TimeBasePair {
    /// The time base, and the pair opened on it with its route made.
    unsafe fn open() -> Self {
        use wz_capi_pico::time_base::{
            zext_owned_time_base_t, zext_time_base_new, zext_time_base_t,
        };
        let mut time_base: Box<zext_owned_time_base_t> = Box::new(std::mem::zeroed());
        let calls = zext_time_base_t {
            struct_size: core::mem::size_of::<zext_time_base_t>(),
            context: std::ptr::null_mut(),
            now_ns: Some(program_now_ns),
            drop: None,
        };
        assert_eq!(
            zext_time_base_new(&mut *time_base, &calls),
            Z_OK,
            "the program's time base is made"
        );
        PAIR_TIME_BASE.store(&mut *time_base, Ordering::SeqCst);
        let pair = Pair::open_shaped(true, on_the_pairs_time_base);
        PAIR_TIME_BASE.store(std::ptr::null_mut(), Ordering::SeqCst);
        Self { pair, time_base }
    }

    /// One round: the program's time moves on and the program says so.
    unsafe fn advance(&self) {
        use wz_capi_pico::time_base::{zext_time_base_advanced, zext_time_base_loan};
        PROGRAM_NS.fetch_add(PROGRAM_STEP_NS, Ordering::SeqCst);
        assert_eq!(
            zext_time_base_advanced(zext_time_base_loan(&*self.time_base)),
            Z_OK,
            "the word is taken"
        );
    }

    /// Close the pair, then let the program's time base go.
    unsafe fn close(self) -> (bool, bool) {
        use wz_capi_pico::time_base::{zext_time_base_drop, zext_time_base_move};
        let Self {
            pair,
            mut time_base,
        } = self;
        let closed = pair.close();
        zext_time_base_drop(zext_time_base_move(&mut *time_base));
        closed
    }
}

/// Window `index` of `round`: the warm-up and the counted rounds.
unsafe fn window(open: &mut Open, round: Round, index: usize) -> Seen {
    for _ in 0..WARM_UP {
        open.run(round);
    }
    std::thread::sleep(SETTLE);
    let place = Round::ALL
        .iter()
        .position(|of| *of == round)
        .unwrap_or(NO_ROUND);
    open_window(0);
    SITE_WINDOW.store(index, Ordering::SeqCst);
    SITE_ROUND.store(place, Ordering::SeqCst);
    for _ in 0..ROUNDS {
        open.run(round);
    }
    std::thread::sleep(SETTLE);
    SITE_ROUND.store(NO_ROUND, Ordering::SeqCst);
    let seen = close_window();
    assert!(
        !seen.fired,
        "a window that fails nothing failed an allocation"
    );
    seen
}

/// Every window of `round`, and the blocks its run took and still held at its end, its warm-ups'
/// among them: capacity a warm-up grows once is heap taken after open as well, and no counted round
/// sees it again.
unsafe fn measure(open: &mut Open, round: Round) -> (Vec<Seen>, u64) {
    let mut seen = Vec::with_capacity(WINDOWS);
    let before = LIVE_ALLOCATIONS.load(Ordering::SeqCst);
    for index in 0..WINDOWS {
        seen.push(window(open, round, index));
    }
    let after = LIVE_ALLOCATIONS.load(Ordering::SeqCst);
    (
        seen,
        u64::try_from(after.saturating_sub(before)).unwrap_or(0),
    )
}

// ---------------------------------------------------------------------------------------------
// The test.

#[test]
#[ignore = "counts the allocations of every operation family after open; Layer C1nh runs via --ignored"]
fn allocations_after_open_are_counted_per_operation_family() {
    let mut names: Vec<&str> = FAMILIES.iter().map(|(name, _, _)| *name).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(
        names.len(),
        FAMILIES.len(),
        "every family has a name of its own"
    );
    for round in Round::ALL {
        assert!(
            FAMILIES.iter().any(|(_, of, _)| *of == round),
            "{round:?} is counted by no family"
        );
    }

    SITES_ON.store(std::env::var_os(SITES_VARIABLE).is_some(), Ordering::SeqCst);
    count_panics();
    mark_calling_thread();
    let (seen, balanced, dropped) = unsafe {
        let mut seen: Vec<(Round, Vec<Seen>, u64)> = Vec::new();
        let (mut balanced, mut dropped) = (true, true);
        for stage in Stage::ALL {
            let rounds: Vec<Round> = Round::ALL
                .into_iter()
                .filter(|round| round.built() && round.stage() == stage)
                .collect();
            if rounds.is_empty() {
                continue;
            }
            let Some(mut open) = stage.open() else {
                continue;
            };
            for round in rounds {
                let (windows, grown) = measure(&mut open, round);
                seen.push((round, windows, grown));
            }
            let (closures, transports) = open.close();
            balanced &= closures;
            dropped &= transports;
        }
        (seen, balanced, dropped)
    };
    assert!(balanced, "every closure the library was handed is dropped");
    assert!(dropped, "both transports are let go");
    assert_eq!(PANICS.load(Ordering::SeqCst), 0, "a thread panicked");

    // With the sites recorded, a window's count holds the records' own allocations too, so the
    // reading is not printed: what is printed is each round's allocations a round, at each site.
    if SITES_ON.load(Ordering::SeqCst) {
        let stacks = std::mem::take(&mut *SITES.lock().unwrap_or_else(PoisonError::into_inner));
        let records = stacks
            .into_iter()
            .map(|(round, window, stack)| (round, window, site_of(&stack.to_string())));
        for line in site_lines(records) {
            println!("{line}");
        }
        return;
    }

    let mut reading = String::new();
    for (name, round, part) in FAMILIES {
        let line = match seen.iter().find(|(of, _, _)| *of == round) {
            Some((_, windows, grown)) => {
                let (allocs, bytes, most) = reading_of(windows, part);
                let least = format!("allocs={allocs} bytes={bytes} rounds={ROUNDS}");
                let most = format!("windows={WINDOWS} max_allocs={most} grown={grown}");
                format!("{PREFIX} {name} {least} {most}")
            }
            None => format!("{PREFIX} {name} not-built"),
        };
        println!("{line}");
        reading.push_str(&line);
        reading.push('\n');
    }
    if let Some(path) = std::env::var_os(READING_VARIABLE) {
        std::fs::write(&path, reading)
            .unwrap_or_else(|error| panic!("the reading is written to {path:?}: {error}"));
    }
}

/// The site lines read a site as the reading reads a family: one allocation in every window is
/// one in `ROUNDS` rounds, as the reading of a family allocating once a window is, and a site of
/// one window only reads 0 a round and is told apart by its windows.
#[test]
fn a_site_that_allocates_once_a_window_reads_as_its_family_does() {
    let place = Round::ALL
        .iter()
        .position(|of| *of == Round::MatchingListener)
        .expect("the round is counted");
    let mut records: Vec<(usize, usize, String)> = (0..WINDOWS)
        .map(|window| (place, window, String::from("every")))
        .collect();
    records.push((place, 0, String::from("one")));
    records.push((place, 0, String::from("one")));
    let once = 1.0 / ROUNDS as f64;
    assert_eq!(
        site_lines(records),
        vec![
            format!(
                "{SITE_PREFIX} MatchingListener per_round={once:.2} allocs={WINDOWS} \
                 windows={WINDOWS}/{WINDOWS} every"
            ),
            format!(
                "{SITE_PREFIX} MatchingListener per_round=0.00 allocs=2 windows=1/{WINDOWS} one"
            ),
        ]
    );
}

/// The least receive bound a link holds, which the sessions of the pipe's bound test state for
/// their links: the wider batch and its two-byte length, one whole frame of either kind and no
/// more, so a frame queued unread leaves no room for the next.
#[cfg(feature = "config-limits")]
fn least_link_bound() -> usize {
    wz_session_core::caps::PICO_UNICAST_BATCH_BYTES
        .max(wz_session_core::caps::PICO_MULTICAST_BATCH_BYTES)
        + 2
}

#[cfg(feature = "config-limits")]
unsafe fn least_link_bound_stated(config: &mut wz_capi_pico::z_owned_config_t) {
    let limits = std::ffi::CString::new(format!("APP_LINK_QUEUE_BYTES={}", least_link_bound()))
        .expect("the statement has no NUL");
    assert_eq!(
        wz_capi_pico::zp_config_insert(
            wz_capi_pico::z_config_loan_mut(config),
            wz_capi_pico::config_limits::ZEXT_CONFIG_LIMITS_KEY,
            limits.as_ptr()
        ),
        Z_OK,
        "the sessions state their links' receive bound"
    );
}

/// Over links held to the least bound, a put longer than a batch crosses: its fragments go as
/// whole frames, each filling the receiving link's queue, so the next is refused as full until
/// the session has read the queue down and the pipe hands it in again (zext/transport.h, THE
/// RECEIVE BOUND). The short put is the control: its frame goes in at once.
#[cfg(feature = "config-limits")]
#[test]
fn frames_of_a_whole_batch_cross_links_held_to_the_least_bound() {
    unsafe {
        let pair = Pair::open_shaped(true, least_link_bound_stated);
        let counts = &pair.counts;
        let heard = counts.heard.load(Ordering::SeqCst);
        let mut short = payload();
        assert_eq!(
            put_delivered(pair.dialler(), &mut short),
            Z_OK,
            "a short put is taken"
        );
        assert!(
            wait_for(WAIT_BOUND, || counts.heard.load(Ordering::SeqCst) > heard),
            "a put of one short frame crosses"
        );
        let bound = least_link_bound();
        let length = (bound + bound / 2)
            .min(wz_session_core::caps::PICO_FRAG_MAX_BYTES.saturating_sub(BATCH_HEADROOM));
        assert!(
            length > bound,
            "the build reassembles a put longer than one frame"
        );
        let long = vec![0x5A_u8; length];
        let mut bytes: z_owned_bytes_t = std::mem::zeroed();
        assert_eq!(
            z_bytes_copy_from_buf(&mut bytes, long.as_ptr(), long.len()),
            Z_OK
        );
        let heard = counts.heard.load(Ordering::SeqCst);
        assert_eq!(
            put_delivered(pair.dialler(), &mut bytes),
            Z_OK,
            "a long put is taken"
        );
        assert!(
            wait_for(WAIT_BOUND, || counts.heard.load(Ordering::SeqCst) > heard),
            "a put of frames that each fill the receiving link's queue crosses"
        );
        let (balanced, dropped) = pair.close();
        assert!(balanced, "every closure the library was handed is dropped");
        assert!(dropped, "both transports are let go");
    }
}
