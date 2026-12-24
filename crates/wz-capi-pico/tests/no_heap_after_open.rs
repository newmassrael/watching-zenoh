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
//! the windows; the gate reads no site line. A line with `held` names the site of the blocks a
//! family's run took and still held at its end, its warm-ups' among them: what `grown` counts.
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
// The socket pair's open is the one caller of a plain put.
#[cfg(any(
    feature = "link-tcp",
    all(feature = "link-udp", feature = "udp-listen"),
    feature = "tls-mbedtls",
    all(
        feature = "config-drive",
        feature = "session-step",
        feature = "multi-thread"
    )
))]
use pipe_pair::put;
use pipe_pair::{
    close_window, count_panics, get, mark_calling_thread, open_window, payload, put_delivered,
    reply_closure, view, wait_for, Injecting, Pair, Seen, ANSWERED_GET_TIMEOUT_MS,
    CONGESTION_BLOCK, DATA_KEY, LIVE_ALLOCATIONS, PANICS, WAIT_BOUND,
};

#[global_allocator]
static ALLOCATOR: Sited = Sited;

// ---------------------------------------------------------------------------------------------
// Where the allocations are made, recorded when `WZ_NO_HEAP_SITES` is set.

/// The variable that asks where each counted allocation is made, as well as how many there are.
const SITES_VARIABLE: &str = "WZ_NO_HEAP_SITES";

/// The variable that names the one stage to run, by its name as the step lines print it, so a run
/// that stops in one stage is run again alone; with it set the reading is not printed, as the other
/// stages' families are not counted.
const STAGE_VARIABLE: &str = "WZ_NO_HEAP_STAGE";

/// The variable that asks for each stage run to be opened and closed that many times with no round
/// counted, so an open that fails now and then is run until it does.
const OPENS_VARIABLE: &str = "WZ_NO_HEAP_OPENS";

/// The variable that asks for each stage run to be opened, counted and closed that many times, the
/// windows of every run of a round read together, so a site that allocates now and then is caught;
/// with `WZ_NO_HEAP_STAGE` and `WZ_NO_HEAP_SITES` it repeats the one stage and prints its sites.
const REPEAT_VARIABLE: &str = "WZ_NO_HEAP_REPEAT";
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
/// The stack of each block a family's run took and did not let go yet, its warm-ups' blocks among
/// them, by the block's address: what `grown` counts, while the sites are asked for.
static HELD: Mutex<BTreeMap<usize, Backtrace>> = Mutex::new(BTreeMap::new());
/// Whether a family's run is under way, whose blocks `HELD` keeps.
static HELD_ON: AtomicBool = AtomicBool::new(false);
/// What `HELD` was left with at the end of each family's run, with the place of its round.
static HELD_SITES: Mutex<Vec<(usize, Backtrace)>> = Mutex::new(Vec::new());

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
        let ptr = unsafe { Injecting.alloc(layout) };
        held_from(ptr);
        ptr
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        record_site();
        let ptr = unsafe { Injecting.alloc_zeroed(layout) };
        held_from(ptr);
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // Before the block goes back: past that its address may be another thread's new block.
        held_no_more(ptr);
        unsafe { Injecting.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        record_site();
        let was_held = held_no_more(ptr);
        let moved = unsafe { Injecting.realloc(ptr, layout, new_size) };
        if was_held {
            held_from(if moved.is_null() { ptr } else { moved });
        }
        moved
    }
}

/// Keep the stack of the block at `ptr`, just taken, while a family's run is under way and the
/// sites are asked for. The record's own blocks are not kept.
fn held_from(ptr: *mut u8) {
    if ptr.is_null() || !HELD_ON.load(Ordering::Relaxed) || RECORDING.with(Cell::get) {
        return;
    }
    RECORDING.with(|recording| recording.set(true));
    let stack = Backtrace::force_capture();
    HELD.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(ptr as usize, stack);
    RECORDING.with(|recording| recording.set(false));
}

/// Let the record of the block at `ptr` go; whether there was one.
fn held_no_more(ptr: *mut u8) -> bool {
    if !HELD_ON.load(Ordering::Relaxed) || RECORDING.with(Cell::get) {
        return false;
    }
    RECORDING.with(|recording| recording.set(true));
    let stack = HELD
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(&(ptr as usize));
    let held = stack.is_some();
    drop(stack);
    RECORDING.with(|recording| recording.set(false));
    held
}

/// Move what the run of the round at `place` still holds to `HELD_SITES`.
fn end_held(place: usize) {
    HELD_ON.store(false, Ordering::SeqCst);
    let held = std::mem::take(&mut *HELD.lock().unwrap_or_else(PoisonError::into_inner));
    HELD_SITES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .extend(held.into_values().map(|stack| (place, stack)));
}

/// The `no-heap-site:` lines of the blocks the families' runs still held at their ends, one line a
/// round and site.
fn held_lines(records: impl IntoIterator<Item = (usize, String)>) -> Vec<String> {
    let mut sites: BTreeMap<(usize, String), u64> = BTreeMap::new();
    for record in records {
        *sites.entry(record).or_insert(0) += 1;
    }
    sites
        .into_iter()
        .map(|((round, site), blocks)| {
            let name = Round::ALL
                .get(round)
                .map_or_else(|| String::from("?"), |round| format!("{round:?}"));
            format!("{SITE_PREFIX} {name} held={blocks} {site}")
        })
        .collect()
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
        // The frames themselves, innermost first, past those of the record: what a thread the
        // library did not start takes, or its start does.
        (None, _) => {
            let frames: Vec<&str> = frames
                .iter()
                .map(|(symbol, _)| *symbol)
                .skip_while(|symbol| !symbol.contains("GlobalAlloc"))
                .skip_while(|symbol| {
                    ["__rustc::", "alloc::", "core::"]
                        .iter()
                        .any(|library| bare(symbol).starts_with(library))
                        || symbol.contains("GlobalAlloc")
                })
                .take(8)
                .collect();
            format!("(no wz frame) {}", frames.join(" <- "))
        }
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
    PublisherPutDeclared,
    PutWindow,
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
    KeyWireForms,
    LinkUdp,
    LinkTcp,
    TimeBaseAdvanced,
    ClockSource,
    EventRing,
    Supervision,
    ResourceSnapshot,
    SessionMemory,
    Redeclare,
    LinkFacts,
    LinkEventCause,
    LinkPeer,
    PublisherSettings,
    PublisherMetadata,
    EncodingParts,
    PlacedChannels,
    ObjectPool,
    SegmentSender,
    TransferSender,
    TransferReceiver,
    TransferEndpoint,
    AdminSpace,
    GetOptions,
    MatchingLinks,
    LinkSetReads,
    TokenState,
    CapabilityQuery,
    CallbacksRefused,
    LocalityCheck,
    SwitchDoors,
    PublishRetry,
    PublicationOptions,
    PublicationTargets,
    PublicationReachedTargets,
    PublicationFallback,
    GetToPeer,
    KeyexprOnLinks,
    EntityLinkTable,
    KeySetClosed,
    SessionStep,
    ConfigDrive,
    ObjectPoolRegion,
    LinkSettings,
    TxExpiryRun,
    LinkTls,
    LeaseExpiryClose,
    ConfigE2e,
    BehavedPut,
    BehavedPutDroppable,
    BehavedFragments,
    BehavedGet,
    BehavedSubscriberDeclare,
    BehavedAdvancedPut,
    BehavedAdvancedHistory,
    GroupSendHeld,
    GroupRows,
    GroupPublisherPut,
    BehavedLinkTls,
    LinkTlsHeld,
    LogRecord,
    LinkRedial,
    BehavedLinkExpire,
    BehavedLinkRedial,
    Scout,
    BehavedScout,
    SerializeQuota,
    AcceptPast,
    ListenAgain,
    LinkReport,
    QueryRequestId,
    PeerSlots,
    LinkHistoryGate,
    LinkAccessors,
    LocalDelivery,
    LinkDtls,
}

impl Round {
    /// Every round, in the order they are counted.
    const ALL: [Round; 111] = [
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
        Round::PublisherPutDeclared,
        Round::PutWindow,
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
        Round::KeyWireForms,
        Round::LinkUdp,
        Round::LinkTcp,
        Round::TimeBaseAdvanced,
        Round::ClockSource,
        Round::EventRing,
        Round::Supervision,
        Round::ResourceSnapshot,
        Round::SessionMemory,
        Round::Redeclare,
        Round::LinkFacts,
        Round::LinkEventCause,
        Round::LinkPeer,
        Round::PublisherSettings,
        Round::PublisherMetadata,
        Round::EncodingParts,
        Round::PlacedChannels,
        Round::ObjectPool,
        Round::SegmentSender,
        Round::TransferSender,
        Round::TransferReceiver,
        Round::TransferEndpoint,
        Round::AdminSpace,
        Round::GetOptions,
        Round::MatchingLinks,
        Round::LinkSetReads,
        Round::TokenState,
        Round::CapabilityQuery,
        Round::CallbacksRefused,
        Round::LocalityCheck,
        Round::SwitchDoors,
        Round::PublishRetry,
        Round::PublicationOptions,
        Round::PublicationTargets,
        Round::PublicationReachedTargets,
        Round::PublicationFallback,
        Round::GetToPeer,
        Round::KeyexprOnLinks,
        Round::EntityLinkTable,
        Round::KeySetClosed,
        Round::SessionStep,
        Round::ConfigDrive,
        Round::ObjectPoolRegion,
        Round::LinkSettings,
        Round::TxExpiryRun,
        Round::LinkTls,
        Round::LeaseExpiryClose,
        Round::ConfigE2e,
        Round::BehavedPut,
        Round::BehavedPutDroppable,
        Round::BehavedFragments,
        Round::BehavedGet,
        Round::BehavedSubscriberDeclare,
        Round::BehavedAdvancedPut,
        Round::BehavedAdvancedHistory,
        Round::GroupSendHeld,
        Round::GroupRows,
        Round::GroupPublisherPut,
        Round::BehavedLinkTls,
        Round::LinkTlsHeld,
        Round::LogRecord,
        Round::LinkRedial,
        Round::BehavedLinkExpire,
        Round::BehavedLinkRedial,
        Round::Scout,
        Round::BehavedScout,
        Round::SerializeQuota,
        Round::AcceptPast,
        Round::ListenAgain,
        Round::LinkReport,
        Round::QueryRequestId,
        Round::PeerSlots,
        Round::LinkHistoryGate,
        Round::LinkAccessors,
        Round::LocalDelivery,
        Round::LinkDtls,
    ];

    /// The stage whose pair the round calls through.
    fn stage(self) -> Stage {
        match self {
            Round::GroupReceive => Stage::Group,
            Round::SharedKeyIds => Stage::SharedKeyIds,
            Round::KeyWireForms => Stage::KeyWireForms,
            Round::LinkUdp => Stage::Udp,
            Round::LinkTcp => Stage::Tcp,
            Round::TimeBaseAdvanced => Stage::TimeBase,
            Round::ClockSource
            | Round::EventRing
            | Round::Supervision
            | Round::ResourceSnapshot
            | Round::SessionMemory
            | Round::Redeclare
            | Round::LinkFacts
            | Round::LinkEventCause
            | Round::LinkPeer
            | Round::PublisherSettings
            | Round::PublisherMetadata
            | Round::EncodingParts
            | Round::PlacedChannels
            | Round::ObjectPool
            | Round::SegmentSender
            | Round::TransferSender
            | Round::TransferReceiver
            | Round::TransferEndpoint
            | Round::AdminSpace
            | Round::GetOptions
            | Round::LinkReport
            | Round::QueryRequestId
            | Round::MatchingLinks
            | Round::LinkSetReads
            | Round::TokenState
            | Round::CapabilityQuery
            | Round::CallbacksRefused
            | Round::LocalityCheck
            | Round::SerializeQuota => Stage::Doors,
            Round::SwitchDoors
            | Round::PublishRetry
            | Round::PublicationOptions
            | Round::PublicationTargets
            | Round::PublicationReachedTargets
            | Round::GetToPeer
            | Round::KeyexprOnLinks => Stage::Stated,
            Round::KeySetClosed | Round::EntityLinkTable => Stage::KeySet,
            Round::SessionStep => Stage::Stepped,
            Round::ConfigDrive => Stage::Driven,
            Round::ObjectPoolRegion => Stage::Region,
            Round::LinkSettings => Stage::LinkSettings,
            Round::TxExpiryRun => Stage::TxExpiry,
            Round::LinkTls | Round::LinkAccessors => Stage::Tls,
            Round::LinkDtls => Stage::Dtls,
            Round::LocalDelivery => Stage::LocalDelivery,
            Round::LeaseExpiryClose | Round::LinkRedial => Stage::LeaseExpiry,
            Round::BehavedLinkExpire | Round::BehavedLinkRedial => Stage::BehavedLeaseExpiry,
            Round::Scout | Round::BehavedScout => Stage::Scout,
            Round::ConfigE2e => Stage::E2eDocument,
            Round::BehavedPut
            | Round::BehavedPutDroppable
            | Round::BehavedFragments
            | Round::BehavedGet
            | Round::BehavedSubscriberDeclare
            | Round::BehavedAdvancedPut
            | Round::BehavedAdvancedHistory => Stage::Behaviours,
            Round::GroupSendHeld => Stage::GroupHeld,
            Round::GroupRows => Stage::GroupRows,
            Round::PublicationFallback | Round::GroupPublisherPut => Stage::GroupWrites,
            Round::BehavedLinkTls => Stage::BehavedTls,
            Round::LinkTlsHeld => Stage::TlsHeld,
            Round::LogRecord => Stage::LogSink,
            Round::AcceptPast => Stage::AcceptPast,
            Round::ListenAgain => Stage::ListenBehind,
            Round::PeerSlots => Stage::PeerSlots,
            Round::LinkHistoryGate => Stage::LinkHistory,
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
            Round::KeyWireForms => cfg!(feature = "key-wire-forms"),
            Round::LinkUdp => cfg!(all(feature = "link-udp", feature = "udp-listen")),
            Round::LinkTcp => cfg!(feature = "link-tcp"),
            Round::TimeBaseAdvanced => cfg!(feature = "time-base"),
            Round::ClockSource => cfg!(feature = "clock-source"),
            Round::EventRing => cfg!(feature = "event-ring"),
            Round::Supervision => cfg!(feature = "supervision"),
            Round::ResourceSnapshot => cfg!(feature = "resource-snapshot"),
            Round::SessionMemory => cfg!(feature = "session-memory"),
            Round::Redeclare => cfg!(feature = "redeclare"),
            Round::LinkFacts => cfg!(feature = "link-facts"),
            Round::LinkEventCause => cfg!(feature = "link-event-cause"),
            Round::LinkPeer => cfg!(all(feature = "link-peer", feature = "query")),
            Round::PublisherSettings => cfg!(feature = "publisher-settings"),
            Round::PublisherMetadata => cfg!(feature = "publisher-metadata"),
            Round::EncodingParts => cfg!(feature = "encoding-parts"),
            Round::PlacedChannels => cfg!(all(feature = "placed-channels", feature = "query")),
            Round::ObjectPool => cfg!(feature = "object-pool"),
            Round::SegmentSender => cfg!(feature = "segment-sender"),
            Round::TransferSender => cfg!(feature = "transfer-sender"),
            Round::TransferEndpoint => cfg!(feature = "transfer-endpoint"),
            Round::TransferReceiver => cfg!(all(
                feature = "transfer-sender",
                feature = "transfer-receiver"
            )),
            Round::AdminSpace => cfg!(all(feature = "admin-space", feature = "query")),
            Round::GetOptions => cfg!(feature = "get-options"),
            Round::LinkReport => cfg!(feature = "link-report"),
            Round::QueryRequestId => cfg!(all(
                feature = "query-request-id",
                feature = "query",
                feature = "queryable"
            )),
            Round::PeerSlots => cfg!(all(
                feature = "peer-slots",
                feature = "config-policy",
                feature = "lease-expiry-close",
                feature = "time-base",
                feature = "link-facts"
            )),
            Round::LinkHistoryGate => cfg!(all(
                feature = "link-history-gate",
                feature = "lease-expiry-close",
                feature = "time-base",
                feature = "link-facts"
            )),
            Round::MatchingLinks => cfg!(feature = "matching-links"),
            Round::LinkSetReads => cfg!(feature = "link-set-reads"),
            Round::TokenState => cfg!(feature = "token-state"),
            Round::CapabilityQuery => cfg!(feature = "capability-query"),
            Round::CallbacksRefused => cfg!(feature = "callbacks-refused"),
            Round::LocalityCheck => cfg!(feature = "locality-check"),
            Round::SerializeQuota => cfg!(feature = "serialize-quota"),
            Round::AcceptPast => cfg!(all(
                feature = "accept-pending-close",
                feature = "config-policy",
                feature = "config-limits",
                feature = "time-base"
            )),
            Round::ListenAgain => cfg!(all(
                feature = "listen-in-background",
                feature = "config-policy",
                feature = "unstable-api",
                feature = "time-base"
            )),
            Round::SwitchDoors => cfg!(all(feature = "config-policy", feature = "switch-doors")),
            Round::PublishRetry => cfg!(all(feature = "config-policy", feature = "publish-retry")),
            Round::PublicationOptions => cfg!(all(
                feature = "config-policy",
                feature = "publication-options"
            )),
            Round::PublicationTargets => cfg!(all(
                feature = "config-policy",
                feature = "publication-targets"
            )),
            Round::PublicationReachedTargets => cfg!(all(
                feature = "config-policy",
                feature = "publication-reached-targets"
            )),
            Round::GetToPeer => cfg!(all(
                feature = "config-policy",
                feature = "get-to-peer",
                feature = "query"
            )),
            Round::KeyexprOnLinks => {
                cfg!(all(feature = "config-policy", feature = "keyexpr-on-links"))
            }
            Round::EntityLinkTable => cfg!(all(
                feature = "config-policy",
                feature = "entity-link-table",
                feature = "key-set-closed"
            )),
            Round::KeySetClosed => cfg!(all(feature = "config-policy", feature = "key-set-closed")),
            Round::SessionStep => cfg!(all(feature = "session-step", feature = "multi-thread")),
            Round::ConfigDrive => cfg!(all(
                feature = "config-drive",
                feature = "session-step",
                feature = "multi-thread"
            )),
            Round::ObjectPoolRegion => cfg!(feature = "object-pool-region"),
            Round::LinkSettings => cfg!(feature = "link-settings"),
            Round::TxExpiryRun => cfg!(feature = "tx-expiry-run"),
            Round::LinkTls => cfg!(all(feature = "link-tls", feature = "tls-mbedtls")),
            Round::LinkAccessors => cfg!(all(
                feature = "link-accessors",
                feature = "link-tls",
                feature = "tls-mbedtls"
            )),
            Round::LinkDtls => cfg!(feature = "link-dtls"),
            Round::LocalDelivery => cfg!(all(
                feature = "config-policy",
                feature = "locality-options-sub",
                feature = "locality-options-query"
            )),
            Round::LeaseExpiryClose | Round::LinkRedial => cfg!(all(
                feature = "lease-expiry-close",
                feature = "time-base",
                feature = "link-facts"
            )),
            Round::BehavedLinkExpire | Round::BehavedLinkRedial => cfg!(all(
                feature = "lease-expiry-close",
                feature = "time-base",
                feature = "link-facts",
                feature = "config-policy"
            )),
            Round::ConfigE2e => cfg!(feature = "config-e2e"),
            Round::Scout => cfg!(feature = "scout"),
            Round::BehavedScout => cfg!(all(feature = "scout", feature = "config-policy")),
            Round::BehavedPut
            | Round::BehavedPutDroppable
            | Round::BehavedFragments
            | Round::BehavedGet
            | Round::BehavedSubscriberDeclare => cfg!(feature = "config-policy"),
            Round::BehavedAdvancedPut | Round::BehavedAdvancedHistory => {
                cfg!(all(feature = "config-policy", feature = "advanced"))
            }
            Round::GroupSendHeld => cfg!(all(
                feature = "multicast-transport",
                feature = "multicast-send-hold",
                feature = "config-policy"
            )),
            Round::GroupRows => cfg!(feature = "session-groups"),
            Round::PublicationFallback => cfg!(all(
                feature = "multicast-transport",
                feature = "config-policy",
                feature = "publication-fallback"
            )),
            Round::GroupPublisherPut => cfg!(feature = "multicast-transport"),
            Round::BehavedLinkTls => cfg!(all(feature = "config-policy", feature = "tls-mbedtls")),
            Round::LinkTlsHeld => cfg!(all(
                feature = "tls-mbedtls",
                feature = "session-step",
                feature = "multi-thread"
            )),
            Round::LogRecord => cfg!(feature = "log-sink"),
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
            | Round::PublisherPutDeclared
            | Round::PutWindow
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
const FAMILIES: [(&str, Round, Part); 120] = [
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
    // What the listener's receive takes of a publisher's puts, each naming its key by the
    // declaration the dialler told it and each the last one's with another payload.
    (
        "subscriber-receive-publisher",
        Round::PublisherPut,
        Part::Others,
    ),
    // What it takes of such a put after a declaration of the dialler's, which ends what the link
    // keeps of the puts before: the put is read by its key's own row.
    (
        "subscriber-receive-declared",
        Round::PublisherPutDeclared,
        Part::Others,
    ),
    // Two puts inside the program's batch window, and the window's frame sent at its stop.
    ("put-window", Round::PutWindow, Part::All),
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
    // A key expression declared, put by and retracted on a link that names every key whole, and
    // the put's reading by the listener.
    ("key-wire-forms", Round::KeyWireForms, Part::All),
    // A put over a unicast UDP link of the host's sockets and its delivery to the listener.
    ("link-udp", Round::LinkUdp, Part::All),
    // The same over a TCP link of the host's sockets.
    ("link-tcp", Round::LinkTcp, Part::All),
    // The program's word that its time moved on, to two sessions on its time base, and what their
    // read tasks do when it wakes them.
    ("time-base-advanced", Round::TimeBaseAdvanced, Part::All),
    ("clock-source", Round::ClockSource, Part::All),
    ("event-ring", Round::EventRing, Part::All),
    ("supervision", Round::Supervision, Part::All),
    ("resource-snapshot", Round::ResourceSnapshot, Part::All),
    ("session-memory", Round::SessionMemory, Part::All),
    ("redeclare", Round::Redeclare, Part::All),
    ("link-facts", Round::LinkFacts, Part::All),
    ("link-event-cause", Round::LinkEventCause, Part::All),
    ("link-peer", Round::LinkPeer, Part::All),
    ("publisher-settings", Round::PublisherSettings, Part::All),
    // A publisher's attachment changed, read back with its room, and carried by a put of it.
    ("publisher-metadata", Round::PublisherMetadata, Part::All),
    ("encoding-parts", Round::EncodingParts, Part::All),
    ("placed-channels", Round::PlacedChannels, Part::All),
    ("object-pool", Round::ObjectPool, Part::All),
    ("segment-sender", Round::SegmentSender, Part::All),
    ("transfer-sender", Round::TransferSender, Part::All),
    ("transfer-receiver", Round::TransferReceiver, Part::All),
    // A message sent from one transfer endpoint to another, carried until its sender is told it
    // is over.
    ("transfer-endpoint", Round::TransferEndpoint, Part::All),
    ("admin-space", Round::AdminSpace, Part::All),
    ("get-options", Round::GetOptions, Part::All),
    // A get whose sends are reported into the program's array, and one whose queryable reads the
    // id of the request each query came in.
    ("link-report", Round::LinkReport, Part::All),
    ("query-request-id", Round::QueryRequestId, Part::All),
    ("matching-links", Round::MatchingLinks, Part::All),
    ("link-set-reads", Round::LinkSetReads, Part::All),
    ("token-state", Round::TokenState, Part::All),
    ("capability-query", Round::CapabilityQuery, Part::All),
    ("callbacks-refused", Round::CallbacksRefused, Part::All),
    ("locality-check", Round::LocalityCheck, Part::All),
    ("switch-doors", Round::SwitchDoors, Part::All),
    ("publish-retry", Round::PublishRetry, Part::All),
    ("publication-options", Round::PublicationOptions, Part::All),
    ("publication-targets", Round::PublicationTargets, Part::All),
    (
        "publication-reached-targets",
        Round::PublicationReachedTargets,
        Part::All,
    ),
    // A put to a node no link reaches, sent on the group that holds it and reported.
    (
        "publication-fallback",
        Round::PublicationFallback,
        Part::All,
    ),
    ("get-to-peer", Round::GetToPeer, Part::All),
    ("keyexpr-on-links", Round::KeyexprOnLinks, Part::All),
    ("entity-link-table", Round::EntityLinkTable, Part::All),
    ("key-set-closed", Round::KeySetClosed, Part::All),
    ("session-step", Round::SessionStep, Part::All),
    ("config-drive", Round::ConfigDrive, Part::All),
    ("object-pool-region", Round::ObjectPoolRegion, Part::All),
    ("link-settings", Round::LinkSettings, Part::All),
    ("tx-expiry-run", Round::TxExpiryRun, Part::All),
    ("link-tls", Round::LinkTls, Part::All),
    // What a link over TLS answers of itself: the names of its NICs and its peer's certificate name
    // copied out to the program, its priorities and its reliability.
    ("link-accessors", Round::LinkAccessors, Part::All),
    // A put over a link of datagrams sealed under a pre-shared key.
    ("link-dtls", Round::LinkDtls, Part::All),
    // A put a session's own subscriber hears and a get its own queryable answers, neither sent.
    ("local-delivery", Round::LocalDelivery, Part::All),
    // A lease that expired, told to the peer with a Close, and the link let go by both sessions.
    ("lease-expiry-close", Round::LeaseExpiryClose, Part::All),
    // The link stood up again after it expired: the dialler's dial, the listener's accept, the
    // handshake and the declarations each side replays to the other, until a put and a get cross.
    ("link-redial", Round::LinkRedial, Part::All),
    // A put the dialler's document protects and the frame the listener's document judges.
    ("config-e2e", Round::ConfigE2e, Part::All),
    // The rounds of sessions whose policies turn on every behaviour of wz's own the build carries
    // (`Stage::Behaviours`), each read as its twin of the pipe's pair is.
    ("behaviours-put", Round::BehavedPut, Part::Calling),
    ("behaviours-receive", Round::BehavedPut, Part::Others),
    // A put the session may drop, not waited for: what a droppable message's send takes.
    (
        "behaviours-put-droppable",
        Round::BehavedPutDroppable,
        Part::Calling,
    ),
    // A put larger than a batch, cut into fragments and rejoined by the listener.
    (
        "behaviours-fragmented-put",
        Round::BehavedFragments,
        Part::Calling,
    ),
    (
        "behaviours-fragmented-receive",
        Round::BehavedFragments,
        Part::Others,
    ),
    ("behaviours-get", Round::BehavedGet, Part::Calling),
    ("behaviours-reply", Round::BehavedGet, Part::Others),
    (
        "behaviours-subscriber-declare",
        Round::BehavedSubscriberDeclare,
        Part::All,
    ),
    (
        "behaviours-advanced-put",
        Round::BehavedAdvancedPut,
        Part::Calling,
    ),
    (
        "behaviours-advanced-receive",
        Round::BehavedAdvancedPut,
        Part::Others,
    ),
    (
        "behaviours-advanced-history",
        Round::BehavedAdvancedHistory,
        Part::All,
    ),
    // A put whose frame the group's full socket refused, held in the group's slot until the socket
    // has room and sent then (`multicast-send-hold`).
    ("group-send-held", Round::GroupSendHeld, Part::All),
    // A put that crosses the group a member joined by a group row of its config.
    ("session-groups", Round::GroupRows, Part::All),
    // A publisher's put by a member whose session is in its group alone, which the puts after the
    // first may be sent as that one was.
    ("group-publisher-put", Round::GroupPublisherPut, Part::All),
    // A put over TLS between sessions whose policies turn on every behaviour of wz's own.
    ("behaviours-link-tls", Round::BehavedLinkTls, Part::All),
    // A put over TLS on a link kept full, its sealed record held until a step of the peer reads,
    // and that step's read.
    ("link-tls-held", Round::LinkTlsHeld, Part::All),
    // A record of the library's log written and handed to the program's sink.
    ("log-sink", Round::LogRecord, Part::All),
    (
        "behaviours-link-expire",
        Round::BehavedLinkExpire,
        Part::All,
    ),
    (
        "behaviours-link-redial",
        Round::BehavedLinkRedial,
        Part::All,
    ),
    // A scout a program asks for beside its sessions: its window's sockets opened, its Scout sent,
    // what the window reads judged, and the sockets closed.
    ("scout", Round::Scout, Part::All),
    ("behaviours-scout", Round::BehavedScout, Part::All),
    // A run of bytes and a number written through a serializer held to the process's quota, the
    // serializer finished into a payload, and one number serialized whole by the one-value door.
    ("serialize-quota", Round::SerializeQuota, Part::All),
    // A link the listener's program hands it while a handshake holds the one place of
    // `MAX_ACCEPT_PENDING`, taken and closed at once under the `accept-pending-close` policy.
    ("accept-pending-close", Round::AcceptPast, Part::All),
    // The listen locator the program refused at the open, listened on again behind it under the
    // `listen-in-background` policy once the program's time passes the wait, and refused again.
    ("listen-in-background", Round::ListenAgain, Part::All),
    // A link dialled again whose node the table of peers gives its slot, and a put to that slot.
    ("peer-slots", Round::PeerSlots, Part::All),
    // A link dialled again that carries an advanced publisher's puts once the history of its node
    // was answered, and hands them to the advanced subscriber once that history ended.
    ("link-history-gate", Round::LinkHistoryGate, Part::All),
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
        use wz_capi_pico::e2e_receiver::{zext_e2e_receiver_judge, zext_e2e_receiver_loan};
        use wz_capi_pico::e2e_sender::{zext_e2e_sender_loan, zext_e2e_sender_protect};
        use wz_capi_pico::e2e_verdict::{zext_e2e_verdict_t, ZEXT_E2E_FIRST, ZEXT_E2E_OK};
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
        use wz_capi_pico::e2e_receiver::zext_e2e_receiver_loan;
        use wz_capi_pico::e2e_sender::zext_e2e_sender_loan;
        use wz_capi_pico::e2e_verdict::{zext_e2e_verdict_t, ZEXT_E2E_FIRST, ZEXT_E2E_OK};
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
/// host profile's advanced plane holds.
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
        let advanced = Self {
            publisher,
            subscriber: Self::subscriber(pair),
        };
        advanced.converge(&pair.counts);
        advanced
    }

    /// Put through the advanced publisher until the advanced subscriber hears one. The publisher's
    /// write filter sends nothing until the dialler has heard the subscriber's declaration, which
    /// crosses the pipe after the declaration returns: a put made before then is taken (`Z_OK`)
    /// and sent nowhere, as pico's is, and the history the subscriber asked for as it was declared
    /// held nothing yet. Each put is given a moment to cross before the next, so one in flight is
    /// not followed by another the round would hear later.
    unsafe fn converge(&self, counts: &pipe_pair::Counts) {
        use wz_capi_pico::advanced::{ze_advanced_publisher_loan, ze_advanced_publisher_put};
        const EACH: Duration = Duration::from_millis(50);
        let heard = counts.heard.load(Ordering::SeqCst);
        let tries = WAIT_BOUND.as_millis() / EACH.as_millis();
        let crossed = (0..tries).any(|_| {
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
            wait_for(EACH, || counts.heard.load(Ordering::SeqCst) > heard)
        });
        assert!(crossed, "no advanced put crossed within {WAIT_BOUND:?}");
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
    /// The payload of a put longer than a batch, which crosses as fragments.
    fragments: Vec<u8>,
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

/// What the sessions of `Stage::Behaviours` are opened with: the bench's config, and every
/// behaviour of wz's own the build carries turned on by its policy, the stateless acceptor by the
/// cookie's. A listener's own two, `listen-in-background` and `accept-pending-close`, act only
/// where a link is accepted, which no round of this stage does after the open.
#[cfg(feature = "config-policy")]
unsafe fn behaved_config(config: &mut wz_capi_pico::z_owned_config_t) {
    bench_config(config);
    behaviours(config);
}

/// Turn on every behaviour of wz's own the build carries by its policy, the stateless acceptor by
/// the cookie's.
#[cfg(feature = "config-policy")]
unsafe fn behaviours(config: &mut wz_capi_pico::z_owned_config_t) {
    // A build of the policy doors that carries none of the behaviours below states none.
    let _ = &config;
    #[cfg(feature = "accept-cookie")]
    state_policy(config, c"handshake-cookie", c"stateless");
    #[cfg(feature = "advanced-node-clock")]
    state_policy(config, c"advanced-node-clock", c"on");
    #[cfg(feature = "advanced-source-retention")]
    state_policy(config, c"advanced-source-retention", c"on");
    #[cfg(feature = "advanced-time-grammar")]
    state_policy(config, c"advanced-time-grammar", c"on");
    #[cfg(feature = "concurrent-reads")]
    state_policy(config, c"concurrent-reads", c"on");
    #[cfg(feature = "dial-address-reader")]
    state_policy(config, c"dial-address-reader", c"on");
    #[cfg(feature = "ext-body-rules")]
    state_policy(config, c"ext-body-rules", c"on");
    #[cfg(feature = "handshake-regions")]
    state_policy(config, c"handshake-regions", c"on");
    #[cfg(feature = "interest-answer")]
    state_policy(config, c"interest-answer", c"on");
    #[cfg(feature = "interest-future")]
    state_policy(config, c"interest-future", c"on");
    #[cfg(feature = "link-admission")]
    state_policy(config, c"link-admission", c"on");
    #[cfg(feature = "multicast-send-hold")]
    state_policy(config, c"multicast-send-hold", c"on");
    #[cfg(feature = "query-replies-with-final")]
    state_policy(config, c"query-replies-with-final", c"on");
    #[cfg(feature = "reassembly-router")]
    state_policy(config, c"reassembly-router", c"on");
    #[cfg(feature = "scout-group-socket")]
    state_policy(config, c"scout-group-socket", c"on");
    #[cfg(feature = "scout-rx-verdicts")]
    state_policy(config, c"scout-rx-verdicts", c"on");
    #[cfg(feature = "scouting-ext-read-past")]
    state_policy(config, c"scouting-ext-read-past", c"on");
    #[cfg(feature = "tx-fragment-credit")]
    state_policy(config, c"tx-fragment-credit", c"on");
    #[cfg(feature = "tx-held-wait")]
    state_policy(config, c"tx-held-wait", c"on");
}

impl Bench {
    #[cfg(feature = "link-tcp")]
    unsafe fn open() -> Self {
        Self::open_with(bench_config)
    }

    /// As `open`, each session's config handed `shape` before it opens.
    #[cfg(feature = "link-tcp")]
    unsafe fn open_with(shape: pipe_pair::Shape) -> Self {
        let pair = Pair::open_shaped(true, shape);
        let batch_len =
            wz_session_core::caps::PICO_UNICAST_BATCH_BYTES.saturating_sub(BATCH_HEADROOM);
        assert!(batch_len > 0, "the build's batch leaves room for a payload");
        let fragments_len = (wz_session_core::caps::PICO_UNICAST_BATCH_BYTES * 2)
            .min(wz_session_core::caps::PICO_FRAG_MAX_BYTES.saturating_sub(BATCH_HEADROOM));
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
            fragments: vec![0x5A; fragments_len],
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
            Round::PutSmall | Round::BehavedPut => {
                let mut bytes = payload();
                self.put_and_hear(&mut bytes);
            }
            Round::BehavedPutDroppable => self.put_droppable(),
            Round::BehavedFragments => self.put_fragments(),
            Round::PutBatch => {
                let mut bytes: z_owned_bytes_t = std::mem::zeroed();
                assert_eq!(
                    z_bytes_copy_from_buf(&mut bytes, self.batch.as_ptr(), self.batch.len()),
                    Z_OK
                );
                self.put_and_hear(&mut bytes);
            }
            Round::Get | Round::BehavedGet => self.get_and_reply(),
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
            Round::SubscriberDeclare | Round::BehavedSubscriberDeclare => self.subscriber_declare(),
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
            Round::PublisherPutDeclared => {
                self.keyexpr_declare();
                self.publisher_put();
            }
            Round::PutWindow => self.put_window(),
            Round::Delete => self.delete(),
            Round::PutEncoded => self.put_encoded(),
            Round::PutTimestamped => self.put_timestamped(),
            Round::PutComposed => self.put_composed(),
            Round::AdvancedPut | Round::BehavedAdvancedPut => {
                #[cfg(feature = "advanced")]
                self.advanced.put_and_hear(&self.pair.counts);
            }
            Round::AdvancedHistory | Round::BehavedAdvancedHistory => {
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
            other => unreachable!("{other:?} runs on its own stage's pair"),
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

    /// Open the dialler's batch window, put twice in it and stop it, and wait for the listener to
    /// hear both puts.
    unsafe fn put_window(&self) {
        let counts = &self.pair.counts;
        let heard = counts.heard.load(Ordering::SeqCst);
        let session = z_session_loan(self.pair.dialler());
        assert_eq!(wz_capi_pico::session::zp_batch_start(session), Z_OK);
        for _ in 0..2 {
            let mut bytes = payload();
            assert_eq!(
                put_delivered(self.pair.dialler(), &mut bytes),
                Z_OK,
                "a put in the batch window is taken"
            );
        }
        assert_eq!(wz_capi_pico::session::zp_batch_stop(session), Z_OK);
        assert!(
            wait_for(WAIT_BOUND, || counts.heard.load(Ordering::SeqCst)
                >= heard + 2),
            "the window's puts did not cross within {WAIT_BOUND:?}"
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

    /// Put a sample the session may drop, as a put of the default options is, and do not wait for
    /// it: a droppable put that finds its link or its session held is let go, and only what the
    /// call takes is read.
    unsafe fn put_droppable(&self) {
        let mut bytes = payload();
        let taken = pipe_pair::put(self.pair.dialler(), &mut bytes);
        assert!(
            taken == Z_OK || taken == wz_capi_pico::result::Z_ERR_TRANSPORT_TX_FAILED,
            "a droppable put is taken or dropped, and answers {taken}"
        );
    }

    /// Put a sample longer than a batch, which leaves as fragments, and wait for the listener to
    /// hear it rejoined.
    unsafe fn put_fragments(&self) {
        assert!(
            self.fragments.len() > wz_session_core::caps::PICO_UNICAST_BATCH_BYTES,
            "the build reassembles a put longer than one batch"
        );
        let mut bytes: z_owned_bytes_t = std::mem::zeroed();
        assert_eq!(
            z_bytes_copy_from_buf(&mut bytes, self.fragments.as_ptr(), self.fragments.len()),
            Z_OK
        );
        self.put_and_hear(&mut bytes);
    }

    /// Ask the listener's queryable from the dialler and wait for the answer and the get's end.
    unsafe fn get_and_reply(&self) {
        let counts = &self.pair.counts;
        let replies = counts.replies.load(Ordering::SeqCst);
        let over = counts.gets_over.load(Ordering::SeqCst);
        let mut closure = reply_closure(counts);
        assert_eq!(
            get(self.pair.dialler(), &mut closure, ANSWERED_GET_TIMEOUT_MS),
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
            ANSWERED_GET_TIMEOUT_MS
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

/// A document the zenoh-c ABI reads too, whose `mode` this ABI writes to the config's key: the
/// config is dropped unopened, so the mode it states opens nothing. Synthetic.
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

/// The budget of each round's scouting window: short, as a round waits for no one's answer.
#[cfg(feature = "scout")]
const SCOUT_BUDGET_MS: u32 = 5;

/// A Hello's callback that keeps nothing of it.
#[cfg(feature = "scout")]
unsafe extern "C" fn hello_seen(
    _hello: *mut wz_capi_pico::scout::z_loaned_hello_t,
    _context: *mut std::ffi::c_void,
) {
}

/// The scouting group of the scout stage, one no other test scouts on.
#[cfg(feature = "scout")]
const SCOUT_GROUP: std::net::Ipv4Addr = std::net::Ipv4Addr::new(224, 0, 0, 239);

/// What the probe of [`ScoutGroup::open`] sends, which no Scout begins with.
#[cfg(feature = "scout")]
const SCOUT_PROBE: &[u8] = b"\0wz-probe";

/// The group the scout stage's scouts ask, on a port of its own and by the loopback interface,
/// so a scout reaches the stage's socket whatever route the host gives the group, and the socket
/// joined to it there, which reads what each scout sent.
#[cfg(feature = "scout")]
struct ScoutGroup {
    socket: std::net::UdpSocket,
    locator: std::ffi::CString,
}

#[cfg(feature = "scout")]
impl ScoutGroup {
    /// The group's socket, joined on the loopback interface. A datagram sent to the group by the
    /// loopback interface must reach it first: a host whose loopback carries no multicast cannot
    /// hold what the stage reads, and is refused by name rather than read as a scout that took
    /// nothing because it asked nobody.
    #[cfg(feature = "link-udp")]
    fn open() -> Self {
        use std::net::{Ipv4Addr, UdpSocket};
        use std::time::Duration;
        let port = wz_host_test_support::free_port();
        let socket =
            UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port)).expect("the group's port binds");
        socket
            .join_multicast_v4(&SCOUT_GROUP, &Ipv4Addr::LOCALHOST)
            .expect("the group is joined on the loopback interface");
        let probe =
            UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("the probe binds the loopback");
        probe
            .send_to(SCOUT_PROBE, (SCOUT_GROUP, port))
            .expect("the probe is sent");
        socket
            .set_read_timeout(Some(Duration::from_millis(500)))
            .expect("a read timeout");
        let mut buffer = [0u8; 16];
        let carried = socket
            .recv_from(&mut buffer)
            .is_ok_and(|(read, _)| buffer.get(..read) == Some(SCOUT_PROBE));
        assert!(
            carried,
            "NOT-MEASURED: this host's loopback interface carries no multicast to a socket joined \
             on it, so the scout stage cannot be read here"
        );
        socket
            .set_nonblocking(true)
            .expect("the group's socket reads without waiting");
        // Named as each host names it: a build without `multicast-locator-keys` reads no address.
        let loopback = if cfg!(target_os = "macos") {
            "lo0"
        } else if cfg!(windows) {
            "Loopback Pseudo-Interface 1"
        } else {
            "lo"
        };
        let locator = std::ffi::CString::new(format!("udp/{SCOUT_GROUP}:{port}#iface={loopback}"))
            .expect("a locator");
        Self { socket, locator }
    }

    /// One scout of a config `shape` states, asking this group: a window of `SCOUT_BUDGET_MS`,
    /// every Hello it reads handed to a callback that keeps nothing, as a program scouts beside
    /// its sessions.
    unsafe fn scout(&self, shape: pipe_pair::Shape) {
        use wz_capi_pico::scout::Z_CONFIG_MULTICAST_LOCATOR_KEY;
        use wz_capi_pico::{
            z_config_default, z_config_loan_mut, z_owned_config_t, zp_config_insert,
        };
        let mut config: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut config), Z_OK);
        shape(&mut config);
        assert_eq!(
            zp_config_insert(
                z_config_loan_mut(&mut config),
                Z_CONFIG_MULTICAST_LOCATOR_KEY,
                self.locator.as_ptr()
            ),
            Z_OK
        );
        scout_window(config);
    }

    /// Whether the scouts reached the group: the stage's socket read at least one datagram that
    /// is not its probe, so the windows the stage counted asked by the loopback.
    fn close(self) -> (bool, bool) {
        let mut buffer = [0u8; 256];
        let mut scouts = 0usize;
        while let Ok((read, _)) = self.socket.recv_from(&mut buffer) {
            if buffer.get(..read) != Some(SCOUT_PROBE) {
                scouts += 1;
            }
        }
        assert!(
            scouts > 0,
            "the stage's scouts reached its group by the loopback"
        );
        (true, true)
    }
}

/// One scout window over `config`, which it consumes.
#[cfg(feature = "scout")]
unsafe fn scout_window(mut config: wz_capi_pico::z_owned_config_t) {
    use wz_capi_pico::scout::{
        z_closure_hello, z_closure_hello_move, z_owned_closure_hello_t, z_scout,
        z_scout_options_default, z_scout_options_t,
    };
    use wz_capi_pico::z_config_move;
    let mut closure: z_owned_closure_hello_t = std::mem::zeroed();
    assert_eq!(
        z_closure_hello(&mut closure, Some(hello_seen), None, std::ptr::null_mut()),
        Z_OK
    );
    let mut options: z_scout_options_t = std::mem::zeroed();
    z_scout_options_default(&mut options);
    options.timeout_ms = SCOUT_BUDGET_MS;
    assert_eq!(
        z_scout(
            z_config_move(&mut config),
            z_closure_hello_move(&mut closure),
            &options
        ),
        Z_OK,
        "a scout runs its window"
    );
}

// ---------------------------------------------------------------------------------------------
// The doors of the wz extensions a program calls on open sessions, beside the bench's.

/// The key the dialling session's liveliness token stands on, whose state a round reads.
/// Synthetic.
#[cfg(feature = "token-state")]
const TOKEN_KEY: &CStr = c"noheap/token";

/// The attachment the `publisher-metadata` family changes its publisher's metadata to.
#[cfg(feature = "publisher-metadata")]
const METADATA_ATTACHMENT: &[u8] = b"metadata";

/// A message longer than one segment of the segment and transfer senders. Synthetic.
#[cfg(any(feature = "segment-sender", feature = "transfer-sender"))]
const LONG_MESSAGE: [u8; 30] = [0x3C; 30];

/// The bytes of each piece the segment sender cuts but a message's last.
#[cfg(feature = "segment-sender")]
const PIECE_BYTES: usize = 8;

/// The values the synthetic segment profile's one free field, `origin`, is given.
#[cfg(feature = "segment-sender")]
const SEGMENT_VALUES: &CStr = c"{\"origin\": 258}";

/// A CRC-16 over a one-byte counter, a two-byte length and the payload: the protection each frame
/// of a transfer carries. Synthetic.
#[cfg(feature = "transfer-sender")]
const TRANSFER_PROTECTION: &CStr = c"{\"name\":\"syn-transfer\",\"fields\":[\
    {\"name\":\"crc\",\"bytes\":2},{\"name\":\"counter\",\"bytes\":1},\
    {\"name\":\"length\",\"bytes\":2}],\
    \"crc\":{\"field\":\"crc\",\"width\":16,\"poly\":\"0x8005\",\"init\":\"0x0000\",\
    \"refin\":true,\"refout\":true,\"xorout\":\"0x0000\",\
    \"cover\":[\"counter\",\"length\",\"@payload\"]},\
    \"length\":{\"field\":\"length\",\"counts\":\"frame\"},\
    \"counter\":{\"field\":\"counter\",\"max_gap\":2,\"timeout_ms\":0}}";

/// A mark, a one-byte number, a two-byte size, an offset in segments of
/// `TRANSFER_SEGMENT_BYTES` and a last flag: the head of each segment of a transfer. Synthetic.
#[cfg(feature = "transfer-sender")]
const TRANSFER_SEGMENTS: &CStr = c"{\"name\":\"t\",\"segments\":{\"fields\":[\
    {\"name\":\"mark\",\"bytes\":1,\"equals\":\"0x5A\"},{\"name\":\"number\",\"bytes\":1},\
    {\"name\":\"size\",\"bytes\":2},{\"name\":\"at\",\"bytes\":2},{\"name\":\"end\",\"bytes\":1}],\
    \"transfer\":\"number\",\"total\":\"size\",\"offset\":\"at\",\"last\":\"end\",\
    \"offset_unit\":\"segments\",\"segment_bytes\":4,\"total_max\":64}}";

/// The bytes of each segment of a transfer but a message's last.
#[cfg(feature = "transfer-sender")]
const TRANSFER_SEGMENT_BYTES: usize = 4;

/// The storage a reply channel is placed in, aligned as the channel doors ask.
#[cfg(all(feature = "placed-channels", feature = "query"))]
#[repr(C, align(16))]
struct ChannelStorage([u8; 16 * 1024]);

/// A transfer sender whose frames are handed straight to a receiver, which joins them back into
/// the message, and the storage the receiver is placed in.
#[cfg(all(feature = "transfer-sender", feature = "transfer-receiver"))]
struct Joining {
    sender: wz_capi_pico::transfer_sender::zext_owned_transfer_sender_t,
    joined: Joined,
    /// Held by the receiver until it is dropped.
    storage: Vec<u8>,
}

/// The receiver a split's frames are handed to, and the messages it completed.
#[cfg(all(feature = "transfer-sender", feature = "transfer-receiver"))]
struct Joined {
    receiver: wz_capi_pico::transfer_receiver::zext_owned_transfer_receiver_t,
    whole: usize,
}

/// Two sessions over the program's pipe, opened with the build's own counts, and what the doors of
/// the wz extensions a program calls on open sessions hold: the dialling session's publisher on the
/// key the listener hears, which the publisher doors and the senders put through, its token, the
/// senders and a receiver, and the listener's admin space. A pair of its own, so what these hold
/// counts against no limit the bench states.
struct Doors {
    pair: Pair,
    publisher: z_owned_publisher_t,
    #[cfg(feature = "token-state")]
    token: wz_capi_pico::liveliness::z_owned_liveliness_token_t,
    /// The number of the event the event log is read from next.
    #[cfg(feature = "event-ring")]
    cursor: u64,
    /// Room for one resource snapshot, made before any round.
    #[cfg(feature = "resource-snapshot")]
    snapshot: Vec<u8>,
    #[cfg(all(feature = "placed-channels", feature = "query"))]
    channel: Box<ChannelStorage>,
    #[cfg(feature = "segment-sender")]
    segments: wz_capi_pico::segment_sender::zext_owned_segment_sender_t,
    #[cfg(feature = "transfer-sender")]
    transfers: wz_capi_pico::transfer_sender::zext_owned_transfer_sender_t,
    #[cfg(all(feature = "transfer-sender", feature = "transfer-receiver"))]
    joining: Joining,
    /// A publisher declared with room for the attachment the metadata round changes it to.
    #[cfg(feature = "publisher-metadata")]
    metadata_publisher: z_owned_publisher_t,
    #[cfg(feature = "transfer-endpoint")]
    endpoints: Box<Endpoints>,
    /// The key of the listening session's admin space document of its session, which the
    /// dialling session asks.
    #[cfg(all(feature = "admin-space", feature = "query"))]
    admin_key: std::ffi::CString,
}

impl Doors {
    unsafe fn open() -> Self {
        #[cfg_attr(
            not(all(feature = "admin-space", feature = "query")),
            allow(unused_mut)
        )]
        let mut pair = Pair::open(true);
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
            "the publisher the doors read and put through is declared"
        );
        #[cfg(feature = "token-state")]
        let token = {
            use wz_capi_pico::liveliness::{
                z_liveliness_declare_token, z_owned_liveliness_token_t,
            };
            let ke = view(TOKEN_KEY);
            let mut token: z_owned_liveliness_token_t = std::mem::zeroed();
            assert_eq!(
                z_liveliness_declare_token(
                    z_session_loan(pair.dialler()),
                    &mut token,
                    z_view_keyexpr_loan(&ke),
                    std::ptr::null(),
                ),
                Z_OK,
                "the token whose state is read is declared"
            );
            token
        };
        #[cfg(feature = "publisher-metadata")]
        let metadata_publisher = {
            use wz_capi_pico::publication::{zext_declare_publisher, zext_publisher_options_t};
            let ke = view(DATA_KEY);
            let room = zext_publisher_options_t {
                attachment_capacity: METADATA_ATTACHMENT.len() as u32,
                ..Default::default()
            };
            let mut publisher: z_owned_publisher_t = std::mem::zeroed();
            assert_eq!(
                zext_declare_publisher(
                    z_session_loan(pair.dialler()),
                    &mut publisher,
                    z_view_keyexpr_loan(&ke),
                    &delivered_publisher_options(),
                    &room,
                ),
                Z_OK,
                "the publisher whose metadata is changed is declared with room for it"
            );
            publisher
        };
        #[cfg(feature = "resource-snapshot")]
        let snapshot = vec![0u8; wz_capi_pico::snapshot::zext_snapshot_get_size()];
        #[cfg(all(feature = "admin-space", feature = "query"))]
        let admin_key = {
            assert_eq!(
                wz_capi_pico::admin_space::zp_start_admin_space(wz_capi_pico::z_session_loan_mut(
                    &mut pair.listener
                )),
                Z_OK,
                "the listening session's admin space starts"
            );
            std::ffi::CString::new(format!("@/{}/pico/session", zid_text(pair.listener())))
                .expect("no NUL in a key")
        };
        Self {
            pair,
            publisher,
            #[cfg(feature = "token-state")]
            token,
            #[cfg(feature = "event-ring")]
            cursor: 0,
            #[cfg(feature = "resource-snapshot")]
            snapshot,
            #[cfg(all(feature = "placed-channels", feature = "query"))]
            channel: Box::new(ChannelStorage([0; 16 * 1024])),
            #[cfg(feature = "segment-sender")]
            segments: segment_sender(),
            #[cfg(feature = "transfer-sender")]
            transfers: transfer_sender(),
            #[cfg(all(feature = "transfer-sender", feature = "transfer-receiver"))]
            joining: Joining::new(),
            #[cfg(feature = "publisher-metadata")]
            metadata_publisher,
            #[cfg(feature = "transfer-endpoint")]
            endpoints: Box::new(Endpoints::new()),
            #[cfg(all(feature = "admin-space", feature = "query"))]
            admin_key,
        }
    }

    /// Run one round of `round`, a round of the doors' stage.
    unsafe fn run(&mut self, round: Round) {
        match round {
            Round::ClockSource => {
                #[cfg(feature = "clock-source")]
                self.clock_source();
            }
            Round::EventRing => {
                #[cfg(feature = "event-ring")]
                self.event_ring();
            }
            Round::Supervision => {
                #[cfg(feature = "supervision")]
                supervision();
            }
            Round::ResourceSnapshot => {
                #[cfg(feature = "resource-snapshot")]
                self.resource_snapshot();
            }
            Round::SessionMemory => {
                #[cfg(feature = "session-memory")]
                self.session_memory();
            }
            Round::Redeclare => {
                #[cfg(feature = "redeclare")]
                assert!(
                    wz_capi_pico::redeclare::zext_session_redeclare(z_session_loan(
                        self.pair.dialler()
                    )) >= 0,
                    "the session's declarations are told again"
                );
            }
            Round::LinkFacts => {
                #[cfg(feature = "link-facts")]
                self.link_facts();
            }
            Round::LinkEventCause => {
                #[cfg(feature = "link-event-cause")]
                self.link_event_cause();
            }
            Round::LinkPeer => {
                #[cfg(all(feature = "link-peer", feature = "query"))]
                self.link_peer();
            }
            Round::PublisherSettings => {
                #[cfg(feature = "publisher-settings")]
                self.publisher_settings();
            }
            Round::PublisherMetadata => {
                #[cfg(feature = "publisher-metadata")]
                self.publisher_metadata();
            }
            Round::EncodingParts => {
                #[cfg(feature = "encoding-parts")]
                encoding_parts();
            }
            Round::PlacedChannels => {
                #[cfg(all(feature = "placed-channels", feature = "query"))]
                self.placed_channel();
            }
            Round::ObjectPool => {
                #[cfg(feature = "object-pool")]
                object_pool();
            }
            Round::SegmentSender => {
                #[cfg(feature = "segment-sender")]
                self.segment_put();
            }
            Round::TransferSender => {
                #[cfg(feature = "transfer-sender")]
                self.transfer_put();
            }
            Round::TransferReceiver => {
                #[cfg(all(feature = "transfer-sender", feature = "transfer-receiver"))]
                self.joining.round();
            }
            Round::TransferEndpoint => {
                #[cfg(feature = "transfer-endpoint")]
                self.endpoints.round();
            }
            Round::AdminSpace => {
                #[cfg(all(feature = "admin-space", feature = "query"))]
                self.admin_space();
            }
            Round::GetOptions => {
                #[cfg(feature = "get-options")]
                self.get_told_its_end();
            }
            Round::LinkReport => {
                #[cfg(feature = "link-report")]
                self.get_reported();
            }
            Round::QueryRequestId => {
                #[cfg(all(
                    feature = "query-request-id",
                    feature = "query",
                    feature = "queryable"
                ))]
                self.get_answered_by_its_id();
            }
            Round::MatchingLinks => {
                #[cfg(feature = "matching-links")]
                self.matching_links();
            }
            Round::LinkSetReads => {
                #[cfg(feature = "link-set-reads")]
                self.link_set_reads();
            }
            Round::TokenState => {
                #[cfg(feature = "token-state")]
                self.token_state();
            }
            Round::CapabilityQuery => {
                #[cfg(feature = "capability-query")]
                assert_eq!(
                    wz_capi_pico::capability::zext_capability_present(27),
                    cfg!(feature = "connectivity"),
                    "the build's capability is told as it was built"
                );
            }
            Round::CallbacksRefused => {
                #[cfg(feature = "callbacks-refused")]
                assert_eq!(zext_callbacks_get_refused(), 0);
            }
            Round::LocalityCheck => {
                #[cfg(feature = "locality-check")]
                {
                    use wz_capi_pico::locality::{
                        zext_locality_allows_local, zext_locality_allows_remote, Z_LOCALITY_REMOTE,
                        Z_LOCALITY_SESSION_LOCAL,
                    };
                    assert!(zext_locality_allows_local(Z_LOCALITY_SESSION_LOCAL));
                    assert!(!zext_locality_allows_remote(Z_LOCALITY_SESSION_LOCAL));
                    assert!(zext_locality_allows_remote(Z_LOCALITY_REMOTE));
                }
            }
            Round::SerializeQuota => {
                #[cfg(feature = "serialize-quota")]
                serialize_quota();
            }
            other => unreachable!("{other:?} runs on its own stage's pair"),
        }
    }

    /// Register a clock read from the system's, say it follows its reference, mint a timestamp
    /// through it and take the clock back.
    #[cfg(feature = "clock-source")]
    unsafe fn clock_source(&self) {
        use wz_capi_pico::clock_source::{
            zext_clock_report, zext_clock_source_register, zext_clock_source_unregister,
            ZEXT_CLOCK_SYNC_ACQUIRED,
        };
        let mut handle = 0u32;
        assert_eq!(
            zext_clock_source_register(&mut handle, Some(system_clock), std::ptr::null_mut()),
            Z_OK,
            "a clock is registered"
        );
        assert_eq!(zext_clock_report(ZEXT_CLOCK_SYNC_ACQUIRED), Z_OK);
        let mut stamp: z_timestamp_t = std::mem::zeroed();
        assert_eq!(
            z_timestamp_new(&mut stamp, z_session_loan(self.pair.dialler())),
            Z_OK,
            "a timestamp is minted through the registered clock"
        );
        assert_eq!(zext_clock_source_unregister(handle), Z_OK);
    }

    /// Write an event and read the log to its end, then say it is read.
    #[cfg(feature = "event-ring")]
    unsafe fn event_ring(&mut self) {
        use wz_capi_pico::event_log::{
            zext_event_advance, zext_event_emit, zext_event_read, zext_event_t, ZEXT_EVENT_EMPTY,
        };
        let args = [1u64, 2];
        assert_eq!(
            zext_event_emit(1, 1, args.as_ptr(), args.len()),
            Z_OK,
            "an event is written"
        );
        let mut read = [0u64; 4];
        loop {
            let mut event = zext_event_t::default();
            assert_eq!(
                zext_event_read(&mut self.cursor, &mut event, read.as_mut_ptr(), read.len()),
                Z_OK
            );
            if event.kind == ZEXT_EVENT_EMPTY {
                break;
            }
        }
        assert_eq!(zext_event_advance(self.cursor), Z_OK);
    }

    /// Take a resource snapshot of the dialling session, when one is due, and read the latest.
    #[cfg(feature = "resource-snapshot")]
    unsafe fn resource_snapshot(&mut self) {
        use wz_capi_pico::snapshot::{zext_snapshot_poll, zext_snapshot_read};
        assert!(
            zext_snapshot_poll(z_session_loan(self.pair.dialler())) >= 0,
            "a snapshot is polled"
        );
        let mut length = 0usize;
        assert_eq!(
            zext_snapshot_read(self.snapshot.as_mut_ptr(), self.snapshot.len(), &mut length),
            Z_OK,
            "the latest snapshot is read"
        );
    }

    /// Read what the dialling session's memory holds, and its first row.
    #[cfg(feature = "session-memory")]
    unsafe fn session_memory(&self) {
        use wz_capi_pico::session_memory::{
            zext_session_get_memory, zext_session_get_memory_row, zext_session_memory_row_t,
            zext_session_memory_t,
        };
        let session = z_session_loan(self.pair.dialler());
        let mut memory = zext_session_memory_t {
            struct_size: std::mem::size_of::<zext_session_memory_t>(),
            ..Default::default()
        };
        assert_eq!(zext_session_get_memory(session, &mut memory), Z_OK);
        assert!(memory.rows > 0, "a session's memory has rows");
        let mut row: zext_session_memory_row_t = std::mem::zeroed();
        row.struct_size = std::mem::size_of::<zext_session_memory_row_t>();
        assert_eq!(zext_session_get_memory_row(session, 0, &mut row), Z_OK);
    }

    /// Read the counts of the dialling session's links, what it counted since its open and where it
    /// is in its life.
    #[cfg(feature = "link-facts")]
    unsafe fn link_facts(&self) {
        use wz_capi_pico::link_facts::{zext_session_get_links, zext_session_links_t};
        let mut links = zext_session_links_t {
            struct_size: std::mem::size_of::<zext_session_links_t>(),
            ..Default::default()
        };
        assert_eq!(
            zext_session_get_links(z_session_loan(self.pair.dialler()), &mut links),
            Z_OK
        );
        assert_eq!(links.dialled, 1, "the dialling session holds its one link");
        #[cfg(feature = "session-counts")]
        {
            use wz_capi_pico::session_counts::{zext_session_counts_t, zext_session_get_counts};
            let mut counts: zext_session_counts_t = std::mem::zeroed();
            counts.struct_size = std::mem::size_of::<zext_session_counts_t>();
            assert_eq!(
                zext_session_get_counts(z_session_loan(self.pair.dialler()), &mut counts),
                Z_OK
            );
            assert!(counts.tx_bytes > 0, "the dialling session sent its open");
        }
        #[cfg(feature = "session-state")]
        {
            use wz_capi_pico::session_state::{
                zext_session_get_state, zext_session_state_t, ZEXT_SESSION_OPEN,
            };
            let mut state: zext_session_state_t = std::mem::zeroed();
            state.struct_size = std::mem::size_of::<zext_session_state_t>();
            assert_eq!(
                zext_session_get_state(z_session_loan(self.pair.dialler()), &mut state),
                Z_OK
            );
            assert_eq!(state.phase, ZEXT_SESSION_OPEN);
        }
    }

    /// Declare a link events listener that is told each event's cause on the dialling session, and
    /// retract it.
    #[cfg(feature = "link-event-cause")]
    unsafe fn link_event_cause(&self) {
        use wz_capi_pico::closures::{
            zext_moved_closure_link_event_with_cause_t, zext_owned_closure_link_event_with_cause_t,
        };
        use wz_capi_pico::connectivity::{
            z_link_events_listener_move, z_owned_link_events_listener_t,
            z_undeclare_link_events_listener, zext_declare_link_events_listener,
        };
        let mut closure = zext_moved_closure_link_event_with_cause_t {
            _this: zext_owned_closure_link_event_with_cause_t {
                context: pipe_pair::context(&self.pair.counts),
                call: None,
                drop: Some(counted_drop),
            },
        };
        let mut listener: z_owned_link_events_listener_t = std::mem::zeroed();
        assert_eq!(
            zext_declare_link_events_listener(
                z_session_loan(self.pair.dialler()),
                &mut listener,
                &mut closure,
                std::ptr::null_mut(),
            ),
            Z_OK,
            "a link events listener with causes is declared"
        );
        assert_eq!(
            z_undeclare_link_events_listener(z_link_events_listener_move(&mut listener)),
            Z_OK,
            "a link events listener with causes is undeclared"
        );
    }

    /// Ask the listener's queryable, each reply asked which node the link it came over reaches,
    /// and wait for the get's end.
    #[cfg(all(feature = "link-peer", feature = "query"))]
    unsafe fn link_peer(&self) {
        let counts = &self.pair.counts;
        let replies = counts.replies.load(Ordering::SeqCst);
        let over = counts.gets_over.load(Ordering::SeqCst);
        let mut closure: wz_capi_pico::z_owned_closure_reply_t = std::mem::zeroed();
        assert_eq!(
            wz_capi_pico::z_closure_reply(
                &mut closure,
                Some(on_reply_peer),
                Some(reply_over),
                pipe_pair::context(counts),
            ),
            Z_OK
        );
        assert_eq!(
            get(self.pair.dialler(), &mut closure, ANSWERED_GET_TIMEOUT_MS),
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
            "a reply tells the node of the link it came over"
        );
    }

    /// Read the publisher's settings, state them again as read, and ask its encoding, of which it
    /// was declared with none.
    #[cfg(feature = "publisher-settings")]
    unsafe fn publisher_settings(&self) {
        use wz_capi_pico::encoding_parts::zext_encoding_parts_t;
        use wz_capi_pico::publisher_settings::{
            zext_publisher_get_encoding, zext_publisher_get_settings, zext_publisher_set_settings,
            zext_publisher_settings_t,
        };
        let publisher = wz_capi_pico::z_publisher_loan(&self.publisher);
        let mut settings = zext_publisher_settings_t {
            struct_size: std::mem::size_of::<zext_publisher_settings_t>(),
            ..Default::default()
        };
        assert_eq!(zext_publisher_get_settings(publisher, &mut settings), Z_OK);
        assert_eq!(zext_publisher_set_settings(publisher, &settings), Z_OK);
        let mut parts: zext_encoding_parts_t = std::mem::zeroed();
        parts.struct_size = std::mem::size_of::<zext_encoding_parts_t>();
        assert_eq!(
            zext_publisher_get_encoding(publisher, &mut parts),
            wz_capi_pico::result::ZEXT_ERR_NOT_FOUND,
            "a publisher declared with no encoding has none"
        );
    }

    /// Change the metadata publisher's attachment, read it and the room it was declared with back,
    /// and put through it, waiting for the listener to hear the put.
    #[cfg(feature = "publisher-metadata")]
    unsafe fn publisher_metadata(&self) {
        use wz_capi_pico::publisher_metadata::{
            zext_publisher_capacity_t, zext_publisher_get_capacity, zext_publisher_get_metadata,
            zext_publisher_metadata_t, zext_publisher_set_metadata, ZEXT_METADATA_ATTACHMENT,
        };
        let publisher = wz_capi_pico::z_publisher_loan(&self.metadata_publisher);
        let changed = zext_publisher_metadata_t {
            stated: ZEXT_METADATA_ATTACHMENT,
            attachment: METADATA_ATTACHMENT.as_ptr(),
            attachment_len: METADATA_ATTACHMENT.len(),
            ..Default::default()
        };
        assert_eq!(
            zext_publisher_set_metadata(publisher, &changed),
            Z_OK,
            "the publisher's attachment is changed within the room it was declared with"
        );
        let mut held = zext_publisher_metadata_t::default();
        assert_eq!(zext_publisher_get_metadata(publisher, &mut held), Z_OK);
        assert_eq!(
            held.stated, ZEXT_METADATA_ATTACHMENT,
            "the attachment is held"
        );
        let mut capacity = zext_publisher_capacity_t {
            struct_size: std::mem::size_of::<zext_publisher_capacity_t>(),
            ..Default::default()
        };
        assert_eq!(zext_publisher_get_capacity(publisher, &mut capacity), Z_OK);
        let counts = &self.pair.counts;
        let heard = counts.heard.load(Ordering::SeqCst);
        let mut bytes = payload();
        assert_eq!(
            wz_capi_pico::z_publisher_put(publisher, z_bytes_move(&mut bytes), std::ptr::null()),
            Z_OK,
            "a put of the publisher is taken with its attachment"
        );
        assert!(
            wait_for(WAIT_BOUND, || counts.heard.load(Ordering::SeqCst) > heard),
            "a put with the publisher's attachment did not cross within {WAIT_BOUND:?}"
        );
    }

    /// Ask the listener's queryable with a reply channel placed in the program's storage, wait for
    /// the get to close it, and take every reply out of it.
    #[cfg(all(feature = "placed-channels", feature = "query"))]
    unsafe fn placed_channel(&mut self) {
        use wz_capi_pico::placed_channel::{
            zext_channel_counts_t, zext_channel_options_default, zext_channel_options_t,
            zext_channel_reply_drop, zext_channel_reply_get_counts, zext_channel_reply_loan,
            zext_channel_reply_move, zext_channel_reply_new_in, zext_channel_reply_try_recv,
            zext_owned_channel_reply_t, ZEXT_CHANNEL_FULL_REFUSE,
        };
        use wz_capi_pico::result::Z_RES_CHANNEL_CLOSED;
        let mut options: zext_channel_options_t = std::mem::zeroed();
        options.struct_size = std::mem::size_of::<zext_channel_options_t>();
        zext_channel_options_default(&mut options);
        options.capacity = 4;
        options.full = ZEXT_CHANNEL_FULL_REFUSE;
        let mut callback: wz_capi_pico::z_owned_closure_reply_t = std::mem::zeroed();
        let mut handle: zext_owned_channel_reply_t = std::mem::zeroed();
        assert_eq!(
            zext_channel_reply_new_in(
                &mut callback,
                &mut handle,
                self.channel.0.as_mut_ptr().cast(),
                std::mem::size_of::<ChannelStorage>(),
                &options,
            ),
            Z_OK,
            "a reply channel is placed"
        );
        assert_eq!(
            get(self.pair.dialler(), &mut callback, ANSWERED_GET_TIMEOUT_MS),
            Z_OK,
            "a get is taken"
        );
        let channel = zext_channel_reply_loan(&handle);
        let closed = || {
            let mut counts: zext_channel_counts_t = std::mem::zeroed();
            counts.struct_size = std::mem::size_of::<zext_channel_counts_t>();
            zext_channel_reply_get_counts(channel, &mut counts) == Z_OK && counts.closed
        };
        assert!(
            wait_for(WAIT_BOUND, closed),
            "a get did not close its channel within {WAIT_BOUND:?}"
        );
        let mut taken = 0usize;
        loop {
            let mut reply: wz_capi_pico::z_owned_reply_t = std::mem::zeroed();
            match zext_channel_reply_try_recv(channel, &mut reply) {
                Z_OK => {
                    taken += 1;
                    wz_capi_pico::z_reply_drop(wz_capi_pico::z_reply_move(&mut reply));
                }
                Z_RES_CHANNEL_CLOSED => break,
                other => panic!("a reply channel answered {other} before its end"),
            }
        }
        assert!(
            taken > 0,
            "the queryable's reply is taken out of the channel"
        );
        zext_channel_reply_drop(zext_channel_reply_move(&mut handle));
    }

    /// Put the long message through the segment sender on the publisher, and wait for the
    /// listener to hear every piece.
    #[cfg(feature = "segment-sender")]
    unsafe fn segment_put(&self) {
        use wz_capi_pico::segment_sender::{
            zext_segment_result_t, zext_segment_sender_loan, zext_segment_sender_put,
        };
        let counts = &self.pair.counts;
        let heard = counts.heard.load(Ordering::SeqCst);
        let mut result = zext_segment_result_t::default();
        assert_eq!(
            zext_segment_sender_put(
                zext_segment_sender_loan(&self.segments),
                wz_capi_pico::z_publisher_loan(&self.publisher),
                LONG_MESSAGE.as_ptr(),
                LONG_MESSAGE.len(),
                PIECE_BYTES,
                std::ptr::null(),
                &mut result,
                std::ptr::null_mut(),
            ),
            Z_OK,
            "a message is put in pieces"
        );
        assert!(result.sent > 1, "the message is cut into pieces");
        assert!(
            wait_for(WAIT_BOUND, || counts.heard.load(Ordering::SeqCst)
                >= heard + result.sent),
            "the pieces did not cross within {WAIT_BOUND:?}"
        );
    }

    /// Put the long message through the transfer sender on the publisher, and wait for the
    /// listener to hear every frame.
    #[cfg(feature = "transfer-sender")]
    unsafe fn transfer_put(&self) {
        use wz_capi_pico::transfer_sender::{
            zext_transfer_result_t, zext_transfer_sender_loan, zext_transfer_sender_put,
        };
        let counts = &self.pair.counts;
        let heard = counts.heard.load(Ordering::SeqCst);
        let mut result = zext_transfer_result_t::default();
        assert_eq!(
            zext_transfer_sender_put(
                zext_transfer_sender_loan(&self.transfers),
                wz_capi_pico::z_publisher_loan(&self.publisher),
                LONG_MESSAGE.as_ptr(),
                LONG_MESSAGE.len(),
                &mut result,
                std::ptr::null_mut(),
            ),
            Z_OK,
            "a message is put as a transfer"
        );
        assert!(result.sent > 1, "the message is cut into segments");
        assert!(
            wait_for(WAIT_BOUND, || counts.heard.load(Ordering::SeqCst)
                >= heard + result.sent),
            "the frames did not cross within {WAIT_BOUND:?}"
        );
    }

    /// Ask the listening session's admin space for its document of its session from the dialling
    /// session, and wait for the answer and the get's end.
    #[cfg(all(feature = "admin-space", feature = "query"))]
    unsafe fn admin_space(&self) {
        let counts = &self.pair.counts;
        let replies = counts.replies.load(Ordering::SeqCst);
        let over = counts.gets_over.load(Ordering::SeqCst);
        let ke = view(&self.admin_key);
        let mut closure = reply_closure(counts);
        let mut options: wz_capi_pico::z_get_options_t = std::mem::zeroed();
        wz_capi_pico::z_get_options_default(&mut options);
        options.timeout_ms = ANSWERED_GET_TIMEOUT_MS;
        assert_eq!(
            wz_capi_pico::z_get(
                z_session_loan(self.pair.dialler()),
                z_view_keyexpr_loan(&ke),
                std::ptr::null(),
                wz_capi_pico::z_closure_reply_move(&mut closure),
                &mut options,
            ),
            Z_OK,
            "a get of the admin space is taken"
        );
        assert!(
            wait_for(WAIT_BOUND, || counts.gets_over.load(Ordering::SeqCst)
                > over),
            "a get of the admin space did not end within {WAIT_BOUND:?}"
        );
        assert!(
            counts.replies.load(Ordering::SeqCst) > replies,
            "the admin space answers its document of the session"
        );
    }

    /// Ask the listener's queryable through the door that tells the get's end, and wait for it.
    #[cfg(feature = "get-options")]
    unsafe fn get_told_its_end(&self) {
        use wz_capi_pico::get_end::{zext_get, zext_get_options_t};
        let counts = &self.pair.counts;
        let replies = counts.replies.load(Ordering::SeqCst);
        let over = counts.gets_over.load(Ordering::SeqCst);
        let ended = GETS_ENDED.load(Ordering::SeqCst);
        let ke = view(pipe_pair::ASK_KEY);
        let mut closure = reply_closure(counts);
        let mut options: wz_capi_pico::z_get_options_t = std::mem::zeroed();
        wz_capi_pico::z_get_options_default(&mut options);
        options.timeout_ms = ANSWERED_GET_TIMEOUT_MS;
        let ext = zext_get_options_t {
            ended: Some(on_get_end),
            ..Default::default()
        };
        assert_eq!(
            zext_get(
                z_session_loan(self.pair.dialler()),
                z_view_keyexpr_loan(&ke),
                std::ptr::null(),
                wz_capi_pico::z_closure_reply_move(&mut closure),
                &mut options,
                &ext,
            ),
            Z_OK,
            "a get told its end is taken"
        );
        assert!(
            wait_for(WAIT_BOUND, || counts.gets_over.load(Ordering::SeqCst)
                > over),
            "a get told its end did not end within {WAIT_BOUND:?}"
        );
        assert!(counts.replies.load(Ordering::SeqCst) > replies);
        assert_eq!(
            GETS_ENDED.load(Ordering::SeqCst),
            ended + 1,
            "the get's end is told once"
        );
    }

    /// Ask the listener's queryable with a report of the get's sends, and wait for its end: the
    /// one link the dialler holds took the send.
    #[cfg(feature = "link-report")]
    unsafe fn get_reported(&self) {
        use wz_capi_pico::get_end::{zext_get, zext_get_options_t};
        use wz_capi_pico::link_report::{zext_link_outcome_t, zext_link_report_t};
        let counts = &self.pair.counts;
        let replies = counts.replies.load(Ordering::SeqCst);
        let over = counts.gets_over.load(Ordering::SeqCst);
        let ke = view(pipe_pair::ASK_KEY);
        let mut closure = reply_closure(counts);
        let mut options: wz_capi_pico::z_get_options_t = std::mem::zeroed();
        wz_capi_pico::z_get_options_default(&mut options);
        options.timeout_ms = ANSWERED_GET_TIMEOUT_MS;
        let mut entries: [zext_link_outcome_t; 2] = std::mem::zeroed();
        let mut report: zext_link_report_t = std::mem::zeroed();
        report.struct_size = std::mem::size_of::<zext_link_report_t>();
        report.entries = entries.as_mut_ptr();
        report.capacity = entries.len();
        let ext = zext_get_options_t {
            report: &mut report,
            ..Default::default()
        };
        assert_eq!(
            zext_get(
                z_session_loan(self.pair.dialler()),
                z_view_keyexpr_loan(&ke),
                std::ptr::null(),
                wz_capi_pico::z_closure_reply_move(&mut closure),
                &mut options,
                &ext,
            ),
            Z_OK,
            "a reported get is taken"
        );
        assert_eq!(
            (report.count, report.past_capacity, entries[0].outcome),
            (1, 0, wz_capi_pico::publication::ZEXT_SEND_SENT),
            "the get's one send is reported"
        );
        assert!(
            wait_for(WAIT_BOUND, || counts.gets_over.load(Ordering::SeqCst)
                > over),
            "a reported get did not end within {WAIT_BOUND:?}"
        );
        assert!(counts.replies.load(Ordering::SeqCst) > replies);
    }

    /// Declare on the listener a queryable that reads the id of the request each query came in,
    /// ask it from the dialler, wait for the get's end, and undeclare it.
    #[cfg(all(feature = "query-request-id", feature = "query", feature = "queryable"))]
    unsafe fn get_answered_by_its_id(&self) {
        let counts = &self.pair.counts;
        let read = REQUEST_IDS_READ.load(Ordering::SeqCst);
        let mut closure: wz_capi_pico::z_owned_closure_query_t = std::mem::zeroed();
        assert_eq!(
            wz_capi_pico::z_closure_query(
                &mut closure,
                Some(on_query_id),
                None,
                std::ptr::null_mut()
            ),
            Z_OK
        );
        let mut queryable: wz_capi_pico::z_owned_queryable_t = std::mem::zeroed();
        assert_eq!(
            pipe_pair::declare_queryable(
                self.pair.listener(),
                REQUEST_ID_KEY,
                &mut closure,
                &mut queryable
            ),
            Z_OK,
            "a queryable is declared"
        );
        let replies = counts.replies.load(Ordering::SeqCst);
        let over = counts.gets_over.load(Ordering::SeqCst);
        let ke = view(REQUEST_ID_KEY);
        let mut closure = reply_closure(counts);
        let mut options: wz_capi_pico::z_get_options_t = std::mem::zeroed();
        wz_capi_pico::z_get_options_default(&mut options);
        options.timeout_ms = ANSWERED_GET_TIMEOUT_MS;
        assert_eq!(
            wz_capi_pico::z_get(
                z_session_loan(self.pair.dialler()),
                z_view_keyexpr_loan(&ke),
                std::ptr::null(),
                wz_capi_pico::z_closure_reply_move(&mut closure),
                &mut options,
            ),
            Z_OK,
            "a get is taken"
        );
        assert!(
            wait_for(WAIT_BOUND, || counts.gets_over.load(Ordering::SeqCst)
                > over),
            "a get did not end within {WAIT_BOUND:?}"
        );
        assert!(counts.replies.load(Ordering::SeqCst) > replies);
        assert_eq!(
            REQUEST_IDS_READ.load(Ordering::SeqCst),
            read + 1,
            "the query tells the id of its request once"
        );
        assert_eq!(
            wz_capi_pico::z_undeclare_queryable(wz_capi_pico::z_queryable_move(&mut queryable)),
            Z_OK,
            "the queryable is undeclared"
        );
    }

    /// Read the links the publisher's matching subscribers are reached over.
    #[cfg(feature = "matching-links")]
    unsafe fn matching_links(&self) {
        use wz_capi_pico::link_reads::{zext_matching_links_t, zext_publisher_get_matching_links};
        let mut links: zext_matching_links_t = std::mem::zeroed();
        links.struct_size = std::mem::size_of::<zext_matching_links_t>();
        assert_eq!(
            zext_publisher_get_matching_links(
                wz_capi_pico::z_publisher_loan(&self.publisher),
                &mut links
            ),
            Z_OK
        );
    }

    /// Read the set of links the publisher was declared on.
    #[cfg(feature = "link-set-reads")]
    unsafe fn link_set_reads(&self) {
        use wz_capi_pico::link_reads::{zext_entity_links_t, zext_publisher_get_link_set};
        let mut links: zext_entity_links_t = std::mem::zeroed();
        links.struct_size = std::mem::size_of::<zext_entity_links_t>();
        assert_eq!(
            zext_publisher_get_link_set(
                wz_capi_pico::z_publisher_loan(&self.publisher),
                &mut links
            ),
            Z_OK
        );
        assert!(
            !links.restricted,
            "a publisher declared with no set has none"
        );
    }

    /// Read the state of the dialling session's token.
    #[cfg(feature = "token-state")]
    unsafe fn token_state(&self) {
        use wz_capi_pico::liveliness::z_liveliness_token_loan;
        use wz_capi_pico::token_state::{
            zext_liveliness_token_get_state, zext_liveliness_token_state_t,
        };
        let mut state: zext_liveliness_token_state_t = std::mem::zeroed();
        state.struct_size = std::mem::size_of::<zext_liveliness_token_state_t>();
        assert_eq!(
            zext_liveliness_token_get_state(z_liveliness_token_loan(&self.token), &mut state),
            Z_OK
        );
    }

    /// Undo what `open` set up, then close the pair.
    unsafe fn close(self) -> (bool, bool) {
        #[cfg_attr(
            not(all(feature = "admin-space", feature = "query")),
            allow(unused_mut)
        )]
        let Self {
            mut pair,
            mut publisher,
            #[cfg(feature = "token-state")]
            mut token,
            #[cfg(feature = "segment-sender")]
            mut segments,
            #[cfg(feature = "transfer-sender")]
            mut transfers,
            #[cfg(all(feature = "transfer-sender", feature = "transfer-receiver"))]
            joining,
            #[cfg(feature = "publisher-metadata")]
            mut metadata_publisher,
            #[cfg(feature = "transfer-endpoint")]
            endpoints,
            ..
        } = self;
        #[cfg(feature = "transfer-endpoint")]
        drop(endpoints);
        #[cfg(feature = "publisher-metadata")]
        assert_eq!(
            z_undeclare_publisher(z_publisher_move(&mut metadata_publisher)),
            Z_OK
        );
        #[cfg(all(feature = "admin-space", feature = "query"))]
        assert_eq!(
            wz_capi_pico::admin_space::zp_stop_admin_space(wz_capi_pico::z_session_loan_mut(
                &mut pair.listener
            )),
            Z_OK
        );
        #[cfg(feature = "segment-sender")]
        {
            use wz_capi_pico::segment_sender::{
                zext_segment_sender_drop, zext_segment_sender_move,
            };
            zext_segment_sender_drop(zext_segment_sender_move(&mut segments));
        }
        #[cfg(feature = "transfer-sender")]
        {
            use wz_capi_pico::transfer_sender::{
                zext_transfer_sender_drop, zext_transfer_sender_move,
            };
            zext_transfer_sender_drop(zext_transfer_sender_move(&mut transfers));
        }
        #[cfg(all(feature = "transfer-sender", feature = "transfer-receiver"))]
        joining.drop_all();
        #[cfg(feature = "token-state")]
        {
            use wz_capi_pico::liveliness::{z_liveliness_token_move, z_liveliness_undeclare_token};
            assert_eq!(
                z_liveliness_undeclare_token(z_liveliness_token_move(&mut token)),
                Z_OK
            );
        }
        assert_eq!(
            z_undeclare_publisher(z_publisher_move(&mut publisher)),
            Z_OK
        );
        pair.close()
    }
}

/// The system's time, read as a registered clock reads it: no allocation, so a clock the library
/// reads adds none to what it counts.
#[cfg(feature = "clock-source")]
unsafe extern "C" fn system_clock(
    secs: *mut u64,
    nanos: *mut u32,
    _context: *mut std::ffi::c_void,
) -> i8 {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    *secs = now.as_secs();
    *nanos = now.subsec_nanos();
    0
}

/// Arm a supervised checkpoint far from its deadline, feed it, have the deadlines checked, read
/// its state and disarm it.
#[cfg(feature = "supervision")]
unsafe fn supervision() {
    use wz_capi_pico::supervision::{
        zext_supervision_check, zext_supervision_feed, zext_supervision_get_state,
        zext_supervision_start, zext_supervision_stop, ZEXT_SUPERVISION_ARMED,
    };
    assert_eq!(
        zext_supervision_start(0, 60_000),
        Z_OK,
        "a checkpoint is armed"
    );
    assert_eq!(zext_supervision_feed(0), Z_OK);
    assert_eq!(zext_supervision_check(), Z_OK);
    assert_eq!(zext_supervision_get_state(0), ZEXT_SUPERVISION_ARMED);
    assert_eq!(zext_supervision_stop(0), Z_OK, "a checkpoint is disarmed");
}

/// Make an encoding with a schema, read its parts and let it go.
#[cfg(feature = "encoding-parts")]
unsafe fn encoding_parts() {
    use wz_capi_pico::encoding_parts::{zext_encoding_get_parts, zext_encoding_parts_t};
    let mut encoding: z_owned_encoding_t = std::mem::zeroed();
    assert_eq!(z_encoding_from_str(&mut encoding, ENCODED.as_ptr()), Z_OK);
    let mut parts: zext_encoding_parts_t = std::mem::zeroed();
    parts.struct_size = std::mem::size_of::<zext_encoding_parts_t>();
    assert_eq!(
        zext_encoding_get_parts(wz_capi_pico::z_encoding_loan(&encoding), &mut parts),
        Z_OK
    );
    assert!(parts.schema_len > 0, "the encoding's schema is read");
    wz_capi_pico::z_encoding_drop(z_encoding_move(&mut encoding));
}

/// Read the first size class of the object pools and the pool of sessions.
#[cfg(feature = "object-pool")]
unsafe fn object_pool() {
    use wz_capi_pico::object_pool::{
        zext_object_pool_class_t, zext_object_pool_get_class, zext_object_pool_get_kind,
        zext_object_pool_kind_t, ZEXT_OBJECT_POOL_KIND_SESSION,
    };
    let mut class = zext_object_pool_class_t {
        struct_size: std::mem::size_of::<zext_object_pool_class_t>(),
        ..Default::default()
    };
    assert_eq!(zext_object_pool_get_class(0, &mut class), Z_OK);
    let mut kind = zext_object_pool_kind_t {
        struct_size: std::mem::size_of::<zext_object_pool_kind_t>(),
        ..Default::default()
    };
    let code = zext_object_pool_get_kind(ZEXT_OBJECT_POOL_KIND_SESSION, &mut kind);
    assert!(
        code == Z_OK || code == wz_capi_pico::result::ZEXT_ERR_UNSUPPORTED,
        "the pool of sessions is read, or the build keeps none: {code}"
    );
}

/// The zid of `session` as `z_id_to_string` spells it.
#[cfg(all(feature = "admin-space", feature = "query"))]
unsafe fn zid_text(session: &wz_capi_pico::z_owned_session_t) -> String {
    use wz_capi_pico::zid::{z_id_to_string, z_info_zid};
    let id = z_info_zid(z_session_loan(session));
    let mut owned: wz_capi_pico::abi::z_owned_string_t = std::mem::zeroed();
    assert_eq!(z_id_to_string(&id, &mut owned), Z_OK);
    let loaned = wz_capi_pico::z_string_loan(&owned);
    let text = std::slice::from_raw_parts(
        wz_capi_pico::z_string_data(loaned).cast::<u8>(),
        wz_capi_pico::z_string_len(loaned),
    );
    let text = String::from_utf8_lossy(text).into_owned();
    wz_capi_pico::z_string_drop(wz_capi_pico::z_string_move(&mut owned));
    text
}

/// A segment sender of the synthetic profile, numbering from 1 and again from 1 past its last.
#[cfg(feature = "segment-sender")]
unsafe fn segment_sender() -> wz_capi_pico::segment_sender::zext_owned_segment_sender_t {
    use wz_capi_pico::segment_sender::{
        zext_owned_segment_sender_t, zext_segment_sender_new, ZEXT_SEGMENT_ROLLOVER_RESTART,
    };
    let profile = std::ffi::CString::new(wz_app_frame::segment_profile::synthetic::PROFILE)
        .expect("no NUL in the profile");
    let mut sender: zext_owned_segment_sender_t = std::mem::zeroed();
    assert_eq!(
        zext_segment_sender_new(
            &mut sender,
            profile.as_ptr(),
            SEGMENT_VALUES.as_ptr(),
            1,
            ZEXT_SEGMENT_ROLLOVER_RESTART,
            std::ptr::null_mut(),
        ),
        Z_OK,
        "the segment sender is made"
    );
    sender
}

/// A transfer sender over a protection of its own, numbering from 1 and again from 1 past its
/// last.
#[cfg(feature = "transfer-sender")]
unsafe fn transfer_sender() -> wz_capi_pico::transfer_sender::zext_owned_transfer_sender_t {
    use wz_capi_pico::e2e_sender::{
        zext_e2e_sender_move, zext_e2e_sender_new, zext_e2e_sender_options_t,
        zext_owned_e2e_sender_t, ZEXT_E2E_ROLLOVER_WRAP,
    };
    use wz_capi_pico::transfer_sender::{
        zext_owned_transfer_sender_t, zext_transfer_sender_new, zext_transfer_sender_options_t,
        ZEXT_TRANSFER_ROLLOVER_RESTART,
    };
    // The one-byte counter is spent after 256 frames, and the bench puts many times that.
    let counting = zext_e2e_sender_options_t {
        rollover: ZEXT_E2E_ROLLOVER_WRAP,
        ..Default::default()
    };
    let mut protection: zext_owned_e2e_sender_t = std::mem::zeroed();
    assert_eq!(
        zext_e2e_sender_new(
            &mut protection,
            TRANSFER_PROTECTION.as_ptr(),
            c"{}".as_ptr(),
            &counting,
            std::ptr::null_mut(),
        ),
        Z_OK,
        "the protection of a transfer is made"
    );
    let options = zext_transfer_sender_options_t {
        first_transfer: 1,
        rollover: ZEXT_TRANSFER_ROLLOVER_RESTART,
        ..Default::default()
    };
    let mut sender: zext_owned_transfer_sender_t = std::mem::zeroed();
    assert_eq!(
        zext_transfer_sender_new(
            &mut sender,
            zext_e2e_sender_move(&mut protection),
            TRANSFER_SEGMENTS.as_ptr(),
            c"{}".as_ptr(),
            TRANSFER_SEGMENT_BYTES,
            &options,
            std::ptr::null_mut(),
        ),
        Z_OK,
        "the transfer sender is made"
    );
    sender
}

#[cfg(all(feature = "transfer-sender", feature = "transfer-receiver"))]
impl Joining {
    /// A sender, and a receiver of one stream placed in storage it sizes.
    unsafe fn new() -> Self {
        use wz_capi_pico::e2e_receiver::{
            zext_e2e_receiver_move, zext_e2e_receiver_new, zext_owned_e2e_receiver_t,
        };
        use wz_capi_pico::transfer_receiver::{
            zext_owned_transfer_receiver_t, zext_transfer_receiver_new_in,
            zext_transfer_receiver_storage_size, zext_transfer_shape_t,
        };
        let shape = zext_transfer_shape_t {
            total_max: 64,
            segment_bytes: TRANSFER_SEGMENT_BYTES,
            streams: 1,
            ..Default::default()
        };
        let mut bytes = 0usize;
        assert_eq!(
            zext_transfer_receiver_storage_size(&shape, &mut bytes),
            Z_OK
        );
        let mut storage = vec![0u8; bytes];
        let mut judge: zext_owned_e2e_receiver_t = std::mem::zeroed();
        assert_eq!(
            zext_e2e_receiver_new(
                &mut judge,
                TRANSFER_PROTECTION.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null_mut(),
            ),
            Z_OK,
            "the judge of a transfer's frames is made"
        );
        let mut receiver: zext_owned_transfer_receiver_t = std::mem::zeroed();
        assert_eq!(
            zext_transfer_receiver_new_in(
                &mut receiver,
                storage.as_mut_ptr(),
                storage.len(),
                &shape,
                zext_e2e_receiver_move(&mut judge),
                TRANSFER_SEGMENTS.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            ),
            Z_OK,
            "the transfer receiver is made"
        );
        Self {
            sender: transfer_sender(),
            joined: Joined { receiver, whole: 0 },
            storage,
        }
    }

    /// Split the long message, each frame handed to the receiver as it is made, which joins the
    /// message whole at its last.
    unsafe fn round(&mut self) {
        use wz_capi_pico::transfer_sender::{
            zext_transfer_result_t, zext_transfer_sender_loan, zext_transfer_sender_split,
        };
        let whole = self.joined.whole;
        let mut result = zext_transfer_result_t::default();
        assert_eq!(
            zext_transfer_sender_split(
                zext_transfer_sender_loan(&self.sender),
                LONG_MESSAGE.as_ptr(),
                LONG_MESSAGE.len(),
                Some(join_frame),
                std::ptr::from_mut(&mut self.joined).cast(),
                &mut result,
                std::ptr::null_mut(),
            ),
            Z_OK,
            "a message is split and its frames received"
        );
        assert_eq!(
            self.joined.whole,
            whole + 1,
            "the receiver joins the message"
        );
    }

    unsafe fn drop_all(self) {
        use wz_capi_pico::transfer_receiver::{
            zext_transfer_receiver_drop, zext_transfer_receiver_move,
        };
        use wz_capi_pico::transfer_sender::{zext_transfer_sender_drop, zext_transfer_sender_move};
        let Self {
            mut sender,
            mut joined,
            storage,
        } = self;
        zext_transfer_sender_drop(zext_transfer_sender_move(&mut sender));
        zext_transfer_receiver_drop(zext_transfer_receiver_move(&mut joined.receiver));
        drop(storage);
    }
}

/// Hand a frame of a split to the receiver of the `Joined` its context is, counting the
/// message it completes.
#[cfg(all(feature = "transfer-sender", feature = "transfer-receiver"))]
unsafe extern "C" fn join_frame(
    frame: *const u8,
    len: usize,
    context: *mut std::ffi::c_void,
) -> wz_capi_pico::ZResult {
    use wz_capi_pico::transfer_receiver::{
        zext_transfer_receipt_t, zext_transfer_receiver_loan, zext_transfer_receiver_receive,
        ZEXT_TRANSFER_CLOSING, ZEXT_TRANSFER_WHOLE,
    };
    let joined = &mut *context.cast::<Joined>();
    let mut receipt = zext_transfer_receipt_t::default();
    let code = zext_transfer_receiver_receive(
        zext_transfer_receiver_loan(&joined.receiver),
        0,
        frame,
        len,
        &mut receipt,
        std::ptr::null_mut(),
    );
    if matches!(receipt.outcome, ZEXT_TRANSFER_CLOSING | ZEXT_TRANSFER_WHOLE) {
        joined.whole += 1;
    }
    code
}

/// The transfer protocol the two endpoints of the `transfer-endpoint` family speak: control
/// messages on one key and pieces on another, each piece put to its receiver.
#[cfg(feature = "transfer-endpoint")]
const ENDPOINT_PROTOCOL: &str = concat!(
    r#"{"name":"asked","transfer":{"layouts":{"#,
    r#""control":{"record":[{"name":"op","bytes":1},{"name":"id","bytes":2},"#,
    r#"{"name":"by","bytes":2},{"name":"for","bytes":2},{"name":"about","bytes":2},"#,
    r#"{"name":"bytes","bytes":4},{"name":"word","bytes":1},{"name":"ms","bytes":2}]},"#,
    r#""chunk":{"record":[{"name":"id","bytes":2},{"name":"at","bytes":2},"#,
    r#"{"name":"end","bytes":1}]}},"#,
    r#""channels":{"control":{"layout":"control","classes":{"#,
    r#""offer":{"when":{"op":1},"roles":{"id":"id","sender":"by","receiver":"for","#,
    r#""target":"about","total":"bytes","lease_ms":"ms"}},"#,
    r#""answer":{"when":{"op":2},"roles":{"id":"id","sender":"by","receiver":"for","#,
    r#""result":"word","retry_ms":"ms"}},"#,
    r#""end":{"when":{"op":3},"roles":{"id":"id","sender":"by","receiver":"for","moved":"bytes"}},"#,
    r#""end_answer":{"when":{"op":4},"roles":{"id":"id","sender":"by","receiver":"for","#,
    r#""result":"word","moved":"bytes"}},"#,
    r#""abort":{"when":{"op":5},"roles":{"id":"id","sender":"by","receiver":"for","#,
    r#""reason":"word"}},"#,
    r#""abort_answer":{"when":{"op":6},"roles":{"id":"id","sender":"by","receiver":"for"}}}},"#,
    r#""pieces":{"layout":"chunk","to":"node","classes":{"#,
    r#""piece":{"roles":{"id":"id","index":"at","last":"end"}}}}},"#,
    r#""pieces":{"size":"first","order":"strict"},"id":{"lsb":0,"width":4},"#,
    r#""results":{"accepted":1,"busy":2,"no_room":3,"invalid_size":5},"#,
    r#""reasons":{"broken":7,"lease":8},"#,
    r#""target":{"keys":"targets"},"total_max":1024}}"#,
    "\0"
);

/// The message every round of the `transfer-endpoint` family sends.
#[cfg(feature = "transfer-endpoint")]
const ENDPOINT_MESSAGE: &[u8] = b"a message the transfer endpoints carry whole";

/// The number the message is announced by.
#[cfg(feature = "transfer-endpoint")]
const ENDPOINT_TARGET: u64 = 5;

/// The bytes of the longest message the receiving endpoint takes.
#[cfg(feature = "transfer-endpoint")]
const ENDPOINT_PLACE_BYTES: usize = 64;

/// The most bytes of a sample either endpoint puts, which is what a round's carrying holds.
#[cfg(feature = "transfer-endpoint")]
const ENDPOINT_PUT_BYTES: usize = 64;

/// The endpoints' time a round lets go by for its message to be over.
#[cfg(feature = "transfer-endpoint")]
const ENDPOINT_ROUND_MS: u64 = 10_000;

/// The node of the endpoint known by `number`.
#[cfg(feature = "transfer-endpoint")]
fn endpoint_node(number: u64) -> wz_capi_pico::zid::z_id_t {
    let mut id = [0; 16];
    id[..8].copy_from_slice(&number.to_le_bytes());
    id[15] = 0x5A;
    wz_capi_pico::zid::z_id_t { id }
}

/// An endpoint known by `me` that sends `messages` at once and receives into `places`, made
/// over storage the door sizes, and that storage.
#[cfg(feature = "transfer-endpoint")]
unsafe fn endpoint(
    me: u64,
    messages: usize,
    places: usize,
) -> (
    wz_capi_pico::transfer_endpoint::zext_owned_transfer_endpoint_t,
    Vec<u8>,
) {
    use wz_capi_pico::transfer_endpoint::{
        zext_owned_transfer_endpoint_t, zext_transfer_endpoint_new_in,
        zext_transfer_endpoint_options_t, zext_transfer_endpoint_shape_t,
        zext_transfer_endpoint_storage_size,
    };
    let shape = zext_transfer_endpoint_shape_t {
        messages,
        receivers: messages,
        places,
        place_bytes: ENDPOINT_PLACE_BYTES,
        ..Default::default()
    };
    let mut bytes = 0usize;
    assert_eq!(
        zext_transfer_endpoint_storage_size(&shape, &mut bytes),
        Z_OK
    );
    let mut storage = vec![0u8; bytes];
    // An endpoint that does not continue holds its sends back for three leases after it is first
    // told the time.
    let options = zext_transfer_endpoint_options_t {
        me,
        piece_bytes: 10,
        put_bytes: ENDPOINT_PUT_BYTES as u32,
        continues: 1,
        ..Default::default()
    };
    let mut owned: zext_owned_transfer_endpoint_t = std::mem::zeroed();
    assert_eq!(
        zext_transfer_endpoint_new_in(
            &mut owned,
            storage.as_mut_ptr(),
            storage.len(),
            &shape,
            ENDPOINT_PROTOCOL.as_ptr().cast(),
            &options,
            std::ptr::null_mut(),
        ),
        Z_OK,
        "the transfer endpoint {me} is made"
    );
    (owned, storage)
}

/// Two transfer endpoints, the one known by 1 sending and the one known by 2 receiving, whose
/// samples a round carries from each to the other as a program's link would.
#[cfg(feature = "transfer-endpoint")]
struct Endpoints {
    /// The endpoints' time, in milliseconds.
    now: u64,
    ends: [wz_capi_pico::transfer_endpoint::zext_owned_transfer_endpoint_t; 2],
    /// The storage each endpoint receives into, its own until it is dropped.
    _storage: [Vec<u8>; 2],
    /// A sample carried, copied out of its endpoint's area before the endpoint is told it was
    /// sent.
    carried: [u8; ENDPOINT_PUT_BYTES],
    /// The messages the receiving endpoint received whole.
    received: usize,
}

#[cfg(feature = "transfer-endpoint")]
impl Endpoints {
    unsafe fn new() -> Self {
        let (sender, sender_storage) = endpoint(1, 1, 0);
        let (receiver, receiver_storage) = endpoint(2, 0, 1);
        Self {
            now: 0,
            ends: [sender, receiver],
            _storage: [sender_storage, receiver_storage],
            carried: [0; ENDPOINT_PUT_BYTES],
            received: 0,
        }
    }

    fn loan(
        &self,
        at: usize,
    ) -> *const wz_capi_pico::transfer_endpoint::zext_loaned_transfer_endpoint_t {
        // SAFETY: the endpoint is this struct's own.
        unsafe { wz_capi_pico::transfer_endpoint::zext_transfer_endpoint_loan(&self.ends[at]) }
    }

    /// Send the message, and carry the endpoints' samples and let their time go by until the
    /// sender is told it is over.
    unsafe fn round(&mut self) {
        use wz_capi_pico::transfer_endpoint::{
            zext_transfer_endpoint_get_next_due, zext_transfer_endpoint_poll,
            zext_transfer_endpoint_send, zext_transfer_recipient_t,
        };
        let to = [zext_transfer_recipient_t {
            number: 2,
            node: endpoint_node(2),
        }];
        let mut number = u32::MAX;
        assert_eq!(
            zext_transfer_endpoint_send(
                self.loan(0),
                ENDPOINT_MESSAGE.as_ptr(),
                ENDPOINT_MESSAGE.len(),
                ENDPOINT_TARGET,
                to.as_ptr(),
                to.len(),
                &mut number,
                std::ptr::null_mut(),
            ),
            Z_OK,
            "a message is sent"
        );
        let received = self.received;
        let end = self.now + ENDPOINT_ROUND_MS;
        let mut over = self.settle(number);
        while !over {
            let mut next = None;
            for at in 0..2 {
                let mut due = 0u64;
                if zext_transfer_endpoint_get_next_due(self.loan(at), &mut due) == Z_OK {
                    next = Some(next.map_or(due, |least: u64| least.min(due)));
                }
            }
            let Some(due) = next.filter(|due| *due <= end) else {
                break;
            };
            self.now = self.now.max(due);
            for at in 0..2 {
                assert_eq!(zext_transfer_endpoint_poll(self.loan(at), self.now), Z_OK);
            }
            over = self.settle(number);
        }
        assert!(
            over,
            "the message sent was not over within {ENDPOINT_ROUND_MS} ms of the endpoints' time"
        );
        assert_eq!(self.received, received + 1, "the message is received whole");
    }

    /// Put everything there is to put now, and read what came of it: whether the sender was told
    /// the message `number` is over.
    unsafe fn settle(&mut self, number: u32) -> bool {
        let mut over = false;
        loop {
            let puts = usize::from(self.step(0)) + usize::from(self.step(1));
            over |= self.listen(number);
            if puts == 0 {
                return over;
            }
        }
    }

    /// Carry one sample of the endpoint at `at` to the other, when it has one.
    unsafe fn step(&mut self, at: usize) -> bool {
        use wz_capi_pico::result::ZEXT_ERR_NOT_FOUND;
        use wz_capi_pico::transfer_endpoint::{
            zext_transfer_endpoint_next_put, zext_transfer_endpoint_receive,
            zext_transfer_endpoint_settle, zext_transfer_put_t, ZEXT_TRANSFER_PUT_SENT,
            ZEXT_TRANSFER_TO_NODE,
        };
        let mut put = zext_transfer_put_t::default();
        let code = zext_transfer_endpoint_next_put(self.loan(at), &mut put);
        if code == ZEXT_ERR_NOT_FOUND {
            return false;
        }
        assert_eq!(code, Z_OK, "a sample to put is read");
        assert!(
            put.len <= ENDPOINT_PUT_BYTES,
            "a sample of {} bytes",
            put.len
        );
        // The sample lies in the endpoint's area only until its next put is asked for.
        self.carried[..put.len].copy_from_slice(std::slice::from_raw_parts(put.bytes, put.len));
        assert_eq!(
            zext_transfer_endpoint_settle(self.loan(at), ZEXT_TRANSFER_PUT_SENT, self.now),
            Z_OK
        );
        let other = 1 - at;
        let for_other = endpoint_node(other as u64 + 1);
        if put.to == ZEXT_TRANSFER_TO_NODE && (!put.has_node || put.node.id != for_other.id) {
            return true;
        }
        let from = endpoint_node(at as u64 + 1);
        assert_eq!(
            zext_transfer_endpoint_receive(
                self.loan(other),
                put.channel,
                self.carried.as_ptr(),
                put.len,
                &from,
                self.now,
            ),
            Z_OK,
            "a sample carried is received"
        );
        true
    }

    /// Read each endpoint's events, giving back at once a message received whole: whether the
    /// sender was told the message `number` is over.
    unsafe fn listen(&mut self, number: u32) -> bool {
        use wz_capi_pico::result::ZEXT_ERR_NOT_FOUND;
        use wz_capi_pico::transfer_endpoint::{
            zext_transfer_endpoint_event_t, zext_transfer_endpoint_give_back,
            zext_transfer_endpoint_next_event, ZEXT_TRANSFER_EVENT_OVER,
            ZEXT_TRANSFER_EVENT_RECEIVED,
        };
        let mut over = false;
        for at in 0..2 {
            loop {
                let mut event = zext_transfer_endpoint_event_t::default();
                let code = zext_transfer_endpoint_next_event(self.loan(at), &mut event);
                if code == ZEXT_ERR_NOT_FOUND {
                    break;
                }
                assert_eq!(code, Z_OK, "an event is read");
                if event.kind == ZEXT_TRANSFER_EVENT_RECEIVED {
                    assert_eq!(
                        std::slice::from_raw_parts(event.whole, event.whole_len),
                        ENDPOINT_MESSAGE,
                        "the message is received as it was sent"
                    );
                    assert_eq!(
                        zext_transfer_endpoint_give_back(self.loan(at), event.place, self.now),
                        Z_OK
                    );
                    self.received += 1;
                }
                over |=
                    at == 0 && event.kind == ZEXT_TRANSFER_EVENT_OVER && event.message == number;
            }
        }
        over
    }
}

#[cfg(feature = "transfer-endpoint")]
impl Drop for Endpoints {
    fn drop(&mut self) {
        use wz_capi_pico::transfer_endpoint::{
            zext_transfer_endpoint_drop, zext_transfer_endpoint_move,
        };
        for end in &mut self.ends {
            // SAFETY: the endpoint is this struct's own, dropped once, before its storage.
            unsafe { zext_transfer_endpoint_drop(zext_transfer_endpoint_move(end)) };
        }
    }
}

/// A reply of the `link-peer` family's get, counted when it tells the node of the link it
/// came over.
#[cfg(all(feature = "link-peer", feature = "query"))]
unsafe extern "C" fn on_reply_peer(
    reply: *mut wz_capi_pico::z_loaned_reply_t,
    context: *mut std::ffi::c_void,
) {
    let mut peer: wz_capi_pico::zid::z_id_t = std::mem::zeroed();
    if wz_capi_pico::link_peer::zext_reply_get_link_peer(reply, &mut peer) == Z_OK {
        (*(context as *const pipe_pair::Counts))
            .replies
            .fetch_add(1, Ordering::SeqCst);
    }
}

/// The drop of a get's closure whose context is a [`pipe_pair::context`]: the get is over.
#[cfg(all(feature = "link-peer", feature = "query"))]
unsafe extern "C" fn reply_over(context: *mut std::ffi::c_void) {
    let counts = std::sync::Arc::from_raw(context as *const pipe_pair::Counts);
    counts.gets_over.fetch_add(1, Ordering::SeqCst);
    counts.dropped.fetch_add(1, Ordering::SeqCst);
}

// The door is exported by the library and reached by no Rust path, as a C program reaches it.
extern "C" {
    #[cfg(feature = "callbacks-refused")]
    fn zext_callbacks_get_refused() -> usize;
}

/// The key the queryable that reads its queries' request ids answers on. Synthetic.
#[cfg(all(feature = "query-request-id", feature = "query", feature = "queryable"))]
const REQUEST_ID_KEY: &CStr = c"noheap/request/id";

/// The queries that told the id of their request, over the run.
#[cfg(all(feature = "query-request-id", feature = "query", feature = "queryable"))]
static REQUEST_IDS_READ: AtomicUsize = AtomicUsize::new(0);

/// Answer a query as the pair's queryable does, once its request's id is read.
#[cfg(all(feature = "query-request-id", feature = "query", feature = "queryable"))]
unsafe extern "C" fn on_query_id(
    query: *const wz_capi_pico::z_loaned_query_t,
    context: *mut std::ffi::c_void,
) {
    let mut id = 0u32;
    if wz_capi_pico::request_id::zext_query_get_request_id(query, &mut id) == Z_OK {
        REQUEST_IDS_READ.fetch_add(1, Ordering::SeqCst);
    }
    pipe_pair::on_query(query, context);
}

/// The ends of gets the door told, over the run.
#[cfg(feature = "get-options")]
static GETS_ENDED: AtomicUsize = AtomicUsize::new(0);

/// A get's end, told before its closure's drop.
#[cfg(feature = "get-options")]
unsafe extern "C" fn on_get_end(
    _end: wz_capi_pico::get_end::zext_get_end_t,
    _context: *mut std::ffi::c_void,
) {
    GETS_ENDED.fetch_add(1, Ordering::SeqCst);
}

/// The open session pair a stage's rounds call through.
///
/// The measured build is the host profile merged onto zenoh-pico's defconfig, which turns on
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
    /// Two sessions over the program's pipe whose link names every key whole.
    KeyWireForms,
    /// Two sessions over the host's UDP sockets on the loopback.
    Udp,
    /// Two sessions over the host's TCP sockets on the loopback.
    Tcp,
    /// Two sessions over the program's pipe whose timers run on a time base the program supplies.
    TimeBase,
    /// Two sessions over the program's pipe, and what the doors of the wz extensions a program
    /// calls on open sessions hold.
    Doors,
    /// Two sessions over the program's pipe whose policies take what the wz doors state.
    Stated,
    /// Two sessions over the program's pipe that handle a closed set of keys.
    KeySet,
    /// Two sessions over the program's pipe, the listening one stepped by the program.
    Stepped,
    /// Two sessions over the host's sockets, the dialling one driven by the program.
    Driven,
    /// Two sessions over the program's pipe, each with its arena in a region of the program's.
    Region,
    /// Two sessions over the program's pipe whose link states its own sequence numbers.
    LinkSettings,
    /// Two sessions over the program's pipe that bound the run of expiries they hold through.
    TxExpiry,
    /// Two sessions over TLS on the loopback.
    Tls,
    /// Two sessions over DTLS on the loopback, under one pre-shared key.
    Dtls,
    /// Two sessions over the program's pipe whose policies let each reach its own subscribers and
    /// queryables.
    LocalDelivery,
    /// Two sessions over the program's pipe on a time base the program supplies, whose link each
    /// round lets expire and the dialler dials again.
    LeaseExpiry,
    /// Two sessions over the program's pipe whose configs' document states the protection of the
    /// key the listener hears.
    E2eDocument,
    /// Two sessions over the program's pipe whose policies turn on every behaviour of wz's own the
    /// build carries.
    Behaviours,
    /// Two members of a group whose policies hold a datagram their full socket refused.
    GroupHeld,
    /// Two members of a group the sending one joined by a group row of its config.
    GroupRows,
    /// Two members of a group, the sending one with a publisher and a policy that lets it address
    /// a write to the receiving one.
    GroupWrites,
    /// Two sessions over TLS whose policies turn on every behaviour of wz's own the build carries.
    BehavedTls,
    /// Two sessions over TLS, the listening one's read task stopped so that the program steps it,
    /// and a thread of the dialler's that keeps the link full.
    TlsHeld,
    /// Two sessions over the program's pipe with the library's log handed to the program's sink.
    LogSink,
    /// The lease expiry stage's pair, its sessions opened with every behaviour on as
    /// `Behaviours`'s are.
    BehavedLeaseExpiry,
    /// No pair: the scouts a program asks for with no session.
    Scout,
    /// Two sessions over the program's pipe on a time base the program supplies, the listener
    /// holding one handshake in the one place its `MAX_ACCEPT_PENDING` keeps, under the
    /// `accept-pending-close` policy.
    AcceptPast,
    /// The listening session alone over the program's pipe on a time base the program supplies,
    /// its listen refused, under the `listen-in-background` policy.
    ListenBehind,
    /// The lease expiry stage's pair, the dialler's config holding a table of peers that gives
    /// the listener a slot.
    PeerSlots,
    /// The lease expiry stage's pair, with an advanced publisher and an advanced subscriber that
    /// gate each new link on the history of its node.
    LinkHistory,
}

impl Stage {
    /// Every stage, in the order its pair is opened.
    const ALL: [Stage; 33] = [
        Stage::Pipe,
        Stage::Group,
        Stage::SharedKeyIds,
        Stage::KeyWireForms,
        Stage::Udp,
        Stage::Tcp,
        Stage::TimeBase,
        Stage::Doors,
        Stage::Stated,
        Stage::KeySet,
        Stage::Stepped,
        Stage::Driven,
        Stage::Region,
        Stage::LinkSettings,
        Stage::TxExpiry,
        Stage::Tls,
        Stage::LeaseExpiry,
        Stage::E2eDocument,
        Stage::Behaviours,
        Stage::GroupHeld,
        Stage::GroupRows,
        Stage::GroupWrites,
        Stage::BehavedTls,
        Stage::TlsHeld,
        Stage::LogSink,
        Stage::BehavedLeaseExpiry,
        Stage::Scout,
        Stage::AcceptPast,
        Stage::ListenBehind,
        Stage::PeerSlots,
        Stage::LinkHistory,
        Stage::Dtls,
        Stage::LocalDelivery,
    ];

    /// The stage's pair, open; `None` in a build without the stage's capability, whose rounds are
    /// then all unbuilt.
    #[cfg(feature = "link-tcp")]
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
            Stage::KeyWireForms => {
                #[cfg(feature = "key-wire-forms")]
                {
                    Some(Open::KeyWireForms(Pair::open_shaped(
                        true,
                        state_keys_named_whole,
                    )))
                }
                #[cfg(not(feature = "key-wire-forms"))]
                {
                    None
                }
            }
            Stage::Tcp => Some(Open::Tcp(open_tcp())),
            Stage::Udp => {
                #[cfg(all(feature = "link-udp", feature = "udp-listen"))]
                {
                    Some(Open::Udp(open_udp()))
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
            Stage::Doors => Some(Open::Doors(Box::new(Doors::open()))),
            Stage::Stated => {
                #[cfg(all(
                    feature = "config-policy",
                    any(
                        feature = "switch-doors",
                        feature = "publish-retry",
                        feature = "publication-options",
                        feature = "get-to-peer",
                        feature = "keyexpr-on-links",
                        feature = "entity-link-table"
                    )
                ))]
                {
                    Some(Open::Stated(Box::new(Stated::open())))
                }
                #[cfg(not(all(
                    feature = "config-policy",
                    any(
                        feature = "switch-doors",
                        feature = "publish-retry",
                        feature = "publication-options",
                        feature = "get-to-peer",
                        feature = "keyexpr-on-links",
                        feature = "entity-link-table"
                    )
                )))]
                {
                    None
                }
            }
            Stage::KeySet => {
                #[cfg(all(feature = "config-policy", feature = "key-set-closed"))]
                {
                    Some(Open::KeySet(Pair::open_shaped(true, state_key_set)))
                }
                #[cfg(not(all(feature = "config-policy", feature = "key-set-closed")))]
                {
                    None
                }
            }
            Stage::Stepped => {
                #[cfg(all(feature = "session-step", feature = "multi-thread"))]
                {
                    Some(Open::Stepped(open_stepped()))
                }
                #[cfg(not(all(feature = "session-step", feature = "multi-thread")))]
                {
                    None
                }
            }
            Stage::Driven => {
                #[cfg(all(
                    feature = "config-drive",
                    feature = "session-step",
                    feature = "multi-thread"
                ))]
                {
                    Some(Open::Driven(open_driven()))
                }
                #[cfg(not(all(
                    feature = "config-drive",
                    feature = "session-step",
                    feature = "multi-thread"
                )))]
                {
                    None
                }
            }
            Stage::Region => {
                #[cfg(feature = "object-pool-region")]
                {
                    Some(Open::Region(open_in_regions()))
                }
                #[cfg(not(feature = "object-pool-region"))]
                {
                    None
                }
            }
            Stage::LinkSettings => {
                #[cfg(feature = "link-settings")]
                {
                    Some(Open::LinkSettings(Pair::open_shaped(
                        true,
                        state_link_settings,
                    )))
                }
                #[cfg(not(feature = "link-settings"))]
                {
                    None
                }
            }
            Stage::TxExpiry => {
                #[cfg(feature = "tx-expiry-run")]
                {
                    Some(Open::TxExpiry(Pair::open_shaped(true, state_expiry_run)))
                }
                #[cfg(not(feature = "tx-expiry-run"))]
                {
                    None
                }
            }
            Stage::Tls => {
                #[cfg(feature = "tls-mbedtls")]
                {
                    Some(Open::Tls(open_tls()))
                }
                #[cfg(not(feature = "tls-mbedtls"))]
                {
                    None
                }
            }
            Stage::Dtls => {
                #[cfg(feature = "link-dtls")]
                {
                    Some(Open::Dtls(open_dtls()))
                }
                #[cfg(not(feature = "link-dtls"))]
                {
                    None
                }
            }
            Stage::LocalDelivery => {
                #[cfg(all(
                    feature = "config-policy",
                    feature = "locality-options-sub",
                    feature = "locality-options-query"
                ))]
                {
                    Some(Open::LocalDelivery(Pair::open_shaped(
                        true,
                        state_local_delivery,
                    )))
                }
                #[cfg(not(all(
                    feature = "config-policy",
                    feature = "locality-options-sub",
                    feature = "locality-options-query"
                )))]
                {
                    None
                }
            }
            Stage::LeaseExpiry => {
                #[cfg(all(
                    feature = "lease-expiry-close",
                    feature = "time-base",
                    feature = "link-facts"
                ))]
                {
                    Some(Open::LeaseExpiry(TimeBasePair::open()))
                }
                #[cfg(not(all(
                    feature = "lease-expiry-close",
                    feature = "time-base",
                    feature = "link-facts"
                )))]
                {
                    None
                }
            }
            Stage::E2eDocument => {
                #[cfg(feature = "config-e2e")]
                {
                    Some(Open::E2eDocument(Pair::open_shaped(true, state_e2e)))
                }
                #[cfg(not(feature = "config-e2e"))]
                {
                    None
                }
            }
            Stage::Behaviours => {
                #[cfg(feature = "config-policy")]
                {
                    Some(Open::Behaviours(Box::new(Bench::open_with(behaved_config))))
                }
                #[cfg(not(feature = "config-policy"))]
                {
                    None
                }
            }
            Stage::GroupHeld => {
                #[cfg(all(
                    feature = "multicast-transport",
                    feature = "multicast-send-hold",
                    feature = "config-policy"
                ))]
                {
                    let holding = pipe_pair::Joining {
                        listen: Some(pipe_pair::GROUP),
                        shape: hold_group_sends,
                    };
                    Some(Open::GroupHeld(GroupPair::open_joining(&holding, &holding)))
                }
                #[cfg(not(all(
                    feature = "multicast-transport",
                    feature = "multicast-send-hold",
                    feature = "config-policy"
                )))]
                {
                    None
                }
            }
            Stage::GroupRows => {
                #[cfg(feature = "session-groups")]
                {
                    Some(Open::GroupRows(open_group_rows()))
                }
                #[cfg(not(feature = "session-groups"))]
                {
                    None
                }
            }
            Stage::GroupWrites => {
                #[cfg(feature = "multicast-transport")]
                {
                    Some(Open::GroupWrites(Box::new(GroupWrites::open())))
                }
                #[cfg(not(feature = "multicast-transport"))]
                {
                    None
                }
            }
            Stage::BehavedTls => {
                #[cfg(all(feature = "config-policy", feature = "tls-mbedtls"))]
                {
                    Some(Open::BehavedTls(open_behaved_tls()))
                }
                #[cfg(not(all(feature = "config-policy", feature = "tls-mbedtls")))]
                {
                    None
                }
            }
            Stage::TlsHeld => {
                #[cfg(all(
                    feature = "tls-mbedtls",
                    feature = "session-step",
                    feature = "multi-thread"
                ))]
                {
                    Some(Open::TlsHeld(TlsHeld::open()))
                }
                #[cfg(not(all(
                    feature = "tls-mbedtls",
                    feature = "session-step",
                    feature = "multi-thread"
                )))]
                {
                    None
                }
            }
            Stage::LogSink => {
                #[cfg(feature = "log-sink")]
                {
                    Some(Open::LogSink(open_logging()))
                }
                #[cfg(not(feature = "log-sink"))]
                {
                    None
                }
            }
            Stage::Scout => {
                #[cfg(feature = "scout")]
                {
                    Some(Open::Scout(ScoutGroup::open()))
                }
                #[cfg(not(feature = "scout"))]
                {
                    None
                }
            }
            Stage::AcceptPast => {
                #[cfg(all(
                    feature = "accept-pending-close",
                    feature = "config-policy",
                    feature = "config-limits",
                    feature = "time-base"
                ))]
                {
                    Some(Open::AcceptPast(TimeBasePair::open_holding_a_handshake()))
                }
                #[cfg(not(all(
                    feature = "accept-pending-close",
                    feature = "config-policy",
                    feature = "config-limits",
                    feature = "time-base"
                )))]
                {
                    None
                }
            }
            Stage::ListenBehind => {
                #[cfg(all(
                    feature = "listen-in-background",
                    feature = "config-policy",
                    feature = "unstable-api",
                    feature = "time-base"
                ))]
                {
                    Some(Open::ListenBehind(TimeBasePair::open_listening_behind()))
                }
                #[cfg(not(all(
                    feature = "listen-in-background",
                    feature = "config-policy",
                    feature = "unstable-api",
                    feature = "time-base"
                )))]
                {
                    None
                }
            }
            Stage::PeerSlots => {
                #[cfg(all(
                    feature = "peer-slots",
                    feature = "config-policy",
                    feature = "lease-expiry-close",
                    feature = "time-base",
                    feature = "link-facts"
                ))]
                {
                    Some(Open::LeaseExpiry(TimeBasePair::open_with(
                        with_the_listeners_slot,
                    )))
                }
                #[cfg(not(all(
                    feature = "peer-slots",
                    feature = "config-policy",
                    feature = "lease-expiry-close",
                    feature = "time-base",
                    feature = "link-facts"
                )))]
                {
                    None
                }
            }
            Stage::LinkHistory => {
                #[cfg(all(
                    feature = "link-history-gate",
                    feature = "lease-expiry-close",
                    feature = "time-base",
                    feature = "link-facts"
                ))]
                {
                    Some(Open::LinkHistory(Box::new(LinkHistory::open())))
                }
                #[cfg(not(all(
                    feature = "link-history-gate",
                    feature = "lease-expiry-close",
                    feature = "time-base",
                    feature = "link-facts"
                )))]
                {
                    None
                }
            }
            Stage::BehavedLeaseExpiry => {
                #[cfg(all(
                    feature = "lease-expiry-close",
                    feature = "time-base",
                    feature = "link-facts",
                    feature = "config-policy"
                ))]
                {
                    Some(Open::LeaseExpiry(TimeBasePair::open_with(
                        behaved_on_the_pairs_time_base,
                    )))
                }
                #[cfg(not(all(
                    feature = "lease-expiry-close",
                    feature = "time-base",
                    feature = "link-facts",
                    feature = "config-policy"
                )))]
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
    #[cfg(feature = "key-wire-forms")]
    KeyWireForms(Pair),
    #[cfg(feature = "link-tcp")]
    Tcp(SocketPair),
    #[cfg(all(feature = "link-udp", feature = "udp-listen"))]
    Udp(SocketPair),
    #[cfg(feature = "time-base")]
    TimeBase(TimeBasePair),
    /// Boxed, as the bench is.
    Doors(Box<Doors>),
    #[cfg(all(
        feature = "config-policy",
        any(
            feature = "switch-doors",
            feature = "publish-retry",
            feature = "publication-options",
            feature = "get-to-peer",
            feature = "keyexpr-on-links",
            feature = "entity-link-table"
        )
    ))]
    Stated(Box<Stated>),
    #[cfg(all(feature = "config-policy", feature = "key-set-closed"))]
    KeySet(Pair),
    #[cfg(all(feature = "session-step", feature = "multi-thread"))]
    Stepped(Pair),
    #[cfg(all(
        feature = "config-drive",
        feature = "session-step",
        feature = "multi-thread"
    ))]
    Driven(SocketPair),
    #[cfg(feature = "object-pool-region")]
    Region(Pair),
    #[cfg(feature = "link-settings")]
    LinkSettings(Pair),
    #[cfg(feature = "tx-expiry-run")]
    TxExpiry(Pair),
    #[cfg(feature = "tls-mbedtls")]
    Tls(SocketPair),
    #[cfg(feature = "link-dtls")]
    Dtls(SocketPair),
    #[cfg(all(
        feature = "config-policy",
        feature = "locality-options-sub",
        feature = "locality-options-query"
    ))]
    LocalDelivery(Pair),
    #[cfg(all(
        feature = "lease-expiry-close",
        feature = "time-base",
        feature = "link-facts"
    ))]
    LeaseExpiry(TimeBasePair),
    /// Boxed, as the bench is.
    #[cfg(all(
        feature = "link-history-gate",
        feature = "lease-expiry-close",
        feature = "time-base",
        feature = "link-facts"
    ))]
    LinkHistory(Box<LinkHistory>),
    #[cfg(feature = "config-e2e")]
    E2eDocument(Pair),
    /// Boxed, as the bench is.
    #[cfg(feature = "config-policy")]
    Behaviours(Box<Bench>),
    #[cfg(all(
        feature = "multicast-transport",
        feature = "multicast-send-hold",
        feature = "config-policy"
    ))]
    GroupHeld(GroupPair),
    #[cfg(feature = "session-groups")]
    GroupRows(GroupPair),
    #[cfg(feature = "multicast-transport")]
    GroupWrites(Box<GroupWrites>),
    #[cfg(all(feature = "config-policy", feature = "tls-mbedtls"))]
    BehavedTls(SocketPair),
    #[cfg(all(
        feature = "tls-mbedtls",
        feature = "session-step",
        feature = "multi-thread"
    ))]
    TlsHeld(TlsHeld),
    #[cfg(feature = "log-sink")]
    LogSink(Pair),
    /// No pair: each round's scout takes a config of its own, and asks the group the stage
    /// listens on.
    #[cfg(feature = "scout")]
    Scout(ScoutGroup),
    #[cfg(all(
        feature = "accept-pending-close",
        feature = "config-policy",
        feature = "config-limits",
        feature = "time-base"
    ))]
    AcceptPast(TimeBasePair),
    #[cfg(all(
        feature = "listen-in-background",
        feature = "config-policy",
        feature = "unstable-api",
        feature = "time-base"
    ))]
    ListenBehind(TimeBasePair),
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
            #[cfg(feature = "key-wire-forms")]
            Open::KeyWireForms(pair) => put_by_a_declared_key(pair),
            #[cfg(feature = "link-tcp")]
            Open::Tcp(pair) => pair.put_and_hear(),
            #[cfg(all(feature = "link-udp", feature = "udp-listen"))]
            Open::Udp(pair) => pair.put_and_hear(),
            #[cfg(feature = "time-base")]
            Open::TimeBase(pair) => pair.advance(),
            Open::Doors(doors) => doors.run(round),
            #[cfg(all(
                feature = "config-policy",
                any(
                    feature = "switch-doors",
                    feature = "publish-retry",
                    feature = "publication-options",
                    feature = "get-to-peer",
                    feature = "keyexpr-on-links",
                    feature = "entity-link-table"
                )
            ))]
            Open::Stated(stated) => stated.run(round),
            #[cfg(all(
                feature = "config-policy",
                feature = "key-set-closed",
                feature = "entity-link-table"
            ))]
            Open::KeySet(pair) if round == Round::EntityLinkTable => declared_by_the_table(pair),
            #[cfg(all(feature = "config-policy", feature = "key-set-closed"))]
            Open::KeySet(pair) => pair_put_and_hear(pair),
            #[cfg(all(feature = "session-step", feature = "multi-thread"))]
            Open::Stepped(pair) => put_and_step(pair),
            #[cfg(all(
                feature = "config-drive",
                feature = "session-step",
                feature = "multi-thread"
            ))]
            Open::Driven(pair) => pair.put_and_hear(),
            #[cfg(feature = "object-pool-region")]
            Open::Region(pair) => region_round(pair),
            #[cfg(feature = "link-settings")]
            Open::LinkSettings(pair) => pair_put_and_hear(pair),
            #[cfg(feature = "tx-expiry-run")]
            Open::TxExpiry(pair) => pair_put_and_hear(pair),
            #[cfg(all(
                feature = "link-accessors",
                feature = "link-tls",
                feature = "tls-mbedtls"
            ))]
            Open::Tls(pair) if round == Round::LinkAccessors => read_link_answers(pair),
            #[cfg(feature = "tls-mbedtls")]
            Open::Tls(pair) => pair.put_and_hear(),
            #[cfg(feature = "link-dtls")]
            Open::Dtls(pair) => pair.put_and_hear(),
            #[cfg(all(
                feature = "config-policy",
                feature = "locality-options-sub",
                feature = "locality-options-query"
            ))]
            Open::LocalDelivery(pair) => deliver_to_itself(pair),
            #[cfg(all(
                feature = "lease-expiry-close",
                feature = "time-base",
                feature = "link-facts"
            ))]
            Open::LeaseExpiry(pair) => pair.run(round),
            #[cfg(all(
                feature = "link-history-gate",
                feature = "lease-expiry-close",
                feature = "time-base",
                feature = "link-facts"
            ))]
            Open::LinkHistory(gated) => gated.round(),
            #[cfg(feature = "config-e2e")]
            Open::E2eDocument(pair) => pair_put_and_hear(pair),
            #[cfg(feature = "config-policy")]
            Open::Behaviours(bench) => bench.run(round),
            #[cfg(all(
                feature = "multicast-transport",
                feature = "multicast-send-hold",
                feature = "config-policy"
            ))]
            Open::GroupHeld(group) => group_send_held(group),
            #[cfg(feature = "session-groups")]
            Open::GroupRows(group) => group_row_put_and_hear(group),
            #[cfg(feature = "multicast-transport")]
            Open::GroupWrites(writes) => writes.run(round),
            #[cfg(all(feature = "config-policy", feature = "tls-mbedtls"))]
            Open::BehavedTls(pair) => pair.put_and_hear(),
            #[cfg(all(
                feature = "tls-mbedtls",
                feature = "session-step",
                feature = "multi-thread"
            ))]
            Open::TlsHeld(held) => held.read_held(),
            #[cfg(feature = "log-sink")]
            Open::LogSink(_) => log_and_hand_on(),
            #[cfg(feature = "scout")]
            Open::Scout(group) => match round {
                Round::Scout => group.scout(pipe_pair::unshaped),
                Round::BehavedScout => {
                    #[cfg(feature = "config-policy")]
                    group.scout(behaved_config);
                }
                other => unreachable!("{other:?} runs on its own stage's pair"),
            },
            #[cfg(all(
                feature = "accept-pending-close",
                feature = "config-policy",
                feature = "config-limits",
                feature = "time-base"
            ))]
            Open::AcceptPast(pair) => pair.close_past_the_bound(),
            #[cfg(all(
                feature = "listen-in-background",
                feature = "config-policy",
                feature = "unstable-api",
                feature = "time-base"
            ))]
            Open::ListenBehind(pair) => pair.listen_again(),
        }
    }

    /// Close the pair: whether every closure the library was handed is dropped, and whether the
    /// transports the pair let go were dropped.
    unsafe fn close(self) -> (bool, bool) {
        match self {
            Open::Pipe(bench) => bench.close(),
            #[cfg(feature = "multicast-transport")]
            Open::Group(group) => close_group(group),
            #[cfg(feature = "shared-key-ids")]
            Open::SharedKeyIds(pair) => pair.close(),
            #[cfg(feature = "key-wire-forms")]
            Open::KeyWireForms(pair) => pair.close(),
            #[cfg(feature = "link-tcp")]
            Open::Tcp(pair) => pair.close(),
            #[cfg(all(feature = "link-udp", feature = "udp-listen"))]
            Open::Udp(pair) => pair.close(),
            #[cfg(feature = "time-base")]
            Open::TimeBase(pair) => pair.close(),
            Open::Doors(doors) => doors.close(),
            #[cfg(all(
                feature = "config-policy",
                any(
                    feature = "switch-doors",
                    feature = "publish-retry",
                    feature = "publication-options",
                    feature = "get-to-peer",
                    feature = "keyexpr-on-links",
                    feature = "entity-link-table"
                )
            ))]
            Open::Stated(stated) => stated.pair.close(),
            #[cfg(all(feature = "config-policy", feature = "key-set-closed"))]
            Open::KeySet(pair) => pair.close(),
            #[cfg(all(feature = "session-step", feature = "multi-thread"))]
            Open::Stepped(mut pair) => {
                assert_eq!(
                    wz_capi_pico::zp_start_read_task(
                        wz_capi_pico::z_session_loan_mut(&mut pair.listener),
                        std::ptr::null()
                    ),
                    Z_OK,
                    "the listening session's read task starts again"
                );
                pair.close()
            }
            #[cfg(all(
                feature = "config-drive",
                feature = "session-step",
                feature = "multi-thread"
            ))]
            Open::Driven(pair) => pair.close(),
            #[cfg(feature = "object-pool-region")]
            Open::Region(pair) => pair.close(),
            #[cfg(feature = "link-settings")]
            Open::LinkSettings(pair) => pair.close(),
            #[cfg(feature = "tx-expiry-run")]
            Open::TxExpiry(pair) => pair.close(),
            #[cfg(feature = "tls-mbedtls")]
            Open::Tls(pair) => pair.close(),
            #[cfg(feature = "link-dtls")]
            Open::Dtls(pair) => pair.close(),
            #[cfg(all(
                feature = "config-policy",
                feature = "locality-options-sub",
                feature = "locality-options-query"
            ))]
            Open::LocalDelivery(pair) => pair.close(),
            #[cfg(all(
                feature = "lease-expiry-close",
                feature = "time-base",
                feature = "link-facts"
            ))]
            Open::LeaseExpiry(pair) => pair.close(),
            #[cfg(all(
                feature = "link-history-gate",
                feature = "lease-expiry-close",
                feature = "time-base",
                feature = "link-facts"
            ))]
            Open::LinkHistory(gated) => gated.close(),
            #[cfg(feature = "config-e2e")]
            Open::E2eDocument(pair) => pair.close(),
            #[cfg(feature = "config-policy")]
            Open::Behaviours(bench) => bench.close(),
            #[cfg(all(
                feature = "multicast-transport",
                feature = "multicast-send-hold",
                feature = "config-policy"
            ))]
            Open::GroupHeld(group) => close_group(group),
            #[cfg(feature = "session-groups")]
            Open::GroupRows(group) => close_group(group),
            #[cfg(feature = "multicast-transport")]
            Open::GroupWrites(writes) => writes.close(),
            #[cfg(all(feature = "config-policy", feature = "tls-mbedtls"))]
            Open::BehavedTls(pair) => pair.close(),
            #[cfg(all(
                feature = "tls-mbedtls",
                feature = "session-step",
                feature = "multi-thread"
            ))]
            Open::TlsHeld(held) => held.close(),
            #[cfg(feature = "log-sink")]
            Open::LogSink(pair) => close_logging(pair),
            #[cfg(feature = "scout")]
            Open::Scout(group) => group.close(),
            #[cfg(all(
                feature = "accept-pending-close",
                feature = "config-policy",
                feature = "config-limits",
                feature = "time-base"
            ))]
            Open::AcceptPast(pair) => pair.close(),
            #[cfg(all(
                feature = "listen-in-background",
                feature = "config-policy",
                feature = "unstable-api",
                feature = "time-base"
            ))]
            Open::ListenBehind(pair) => pair.close(),
        }
    }
}

/// Whether every closure made with a context of `counts` was dropped within the bound.
#[cfg(any(
    feature = "multicast-transport",
    feature = "link-tcp",
    all(feature = "link-udp", feature = "udp-listen"),
    feature = "tls-mbedtls",
    all(
        feature = "config-drive",
        feature = "session-step",
        feature = "multi-thread"
    )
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

/// Close a group pair: whether every closure was dropped. Its transports are released by its
/// drop, which counts none.
#[cfg(feature = "multicast-transport")]
fn close_group(group: GroupPair) -> (bool, bool) {
    let counts = std::sync::Arc::clone(&group.counts);
    drop(group);
    (closures_dropped(&counts), true)
}

/// Two members of one group whose sending one writes to it alone, by a publisher of its own and by
/// puts addressed to the receiving one, which no link of it reaches.
#[cfg(feature = "multicast-transport")]
struct GroupWrites {
    group: GroupPair,
    publisher: z_owned_publisher_t,
    #[cfg(all(feature = "config-policy", feature = "publication-fallback"))]
    receiver_id: wz_capi_pico::zid::z_id_t,
}

/// Let a member address a write to one node.
#[cfg(all(
    feature = "multicast-transport",
    feature = "config-policy",
    feature = "publication-fallback"
))]
unsafe fn address_writes(config: &mut wz_capi_pico::z_owned_config_t) {
    state_policy(config, c"targeted-publication", c"on");
}

#[cfg(feature = "multicast-transport")]
impl GroupWrites {
    /// The pair open, the sender's publisher declared and, in a build that falls back, the sender
    /// holding the receiver as a member: a put addressed to it is sent on the group.
    unsafe fn open() -> Self {
        let sending = pipe_pair::Joining {
            listen: Some(pipe_pair::GROUP),
            #[cfg(all(feature = "config-policy", feature = "publication-fallback"))]
            shape: address_writes,
            #[cfg(not(all(feature = "config-policy", feature = "publication-fallback")))]
            shape: pipe_pair::unshaped,
        };
        let group = GroupPair::open_joining(&pipe_pair::BY_LISTEN_KEY, &sending);
        let ke = view(DATA_KEY);
        let mut publisher: z_owned_publisher_t = std::mem::zeroed();
        assert_eq!(
            z_declare_publisher(
                z_session_loan(group.sender()),
                &mut publisher,
                z_view_keyexpr_loan(&ke),
                &delivered_publisher_options(),
            ),
            Z_OK,
            "the sending member's publisher is declared"
        );
        let writes = Self {
            #[cfg(all(feature = "config-policy", feature = "publication-fallback"))]
            receiver_id: wz_capi_pico::zid::z_info_zid(z_session_loan(group.receiver())),
            group,
            publisher,
        };
        #[cfg(all(feature = "config-policy", feature = "publication-fallback"))]
        assert!(
            wait_for(WAIT_BOUND, || writes.put_to_receiver()),
            "the sending member did not hold the receiving one within {WAIT_BOUND:?}"
        );
        writes
    }

    /// Run one round of `round`, and wait for the receiving member to hear its put.
    unsafe fn run(&self, round: Round) {
        let counts = &self.group.counts;
        let heard = counts.heard.load(Ordering::SeqCst);
        match round {
            Round::PublicationFallback => {
                #[cfg(all(feature = "config-policy", feature = "publication-fallback"))]
                assert!(
                    self.put_to_receiver(),
                    "a put to the group's member is sent on the group"
                );
            }
            Round::GroupPublisherPut => {
                let mut bytes = payload();
                assert_eq!(
                    wz_capi_pico::z_publisher_put(
                        wz_capi_pico::z_publisher_loan(&self.publisher),
                        z_bytes_move(&mut bytes),
                        std::ptr::null(),
                    ),
                    Z_OK,
                    "a publisher's put on the group is taken"
                );
            }
            other => unreachable!("{other:?} runs on its own stage's pair"),
        }
        assert!(
            wait_for(WAIT_BOUND, || counts.heard.load(Ordering::SeqCst) > heard),
            "a put on the group was not heard within {WAIT_BOUND:?}"
        );
    }

    /// Put to the receiving member, which no link reaches, falling back to the group that holds
    /// it: whether the put's report names that group's send as taken.
    #[cfg(all(feature = "config-policy", feature = "publication-fallback"))]
    unsafe fn put_to_receiver(&self) -> bool {
        use wz_capi_pico::link_report::{zext_link_outcome_t, zext_link_report_t};
        use wz_capi_pico::publication::{
            zext_put, zext_put_options_t, ZEXT_SEND_SENT, ZEXT_WRITE_FALLBACK_GROUP,
        };
        let mut entries: [zext_link_outcome_t; 1] = std::mem::zeroed();
        let mut links = zext_link_report_t {
            struct_size: std::mem::size_of::<zext_link_report_t>(),
            reserved_size: [0; 8 - std::mem::size_of::<usize>()],
            entries: entries.as_mut_ptr(),
            capacity: entries.len(),
            count: 0,
            past_capacity: 0,
            group_entries: 0,
            reserved_group_entries: [0; 7],
        };
        let ext = zext_put_options_t {
            destination: &self.receiver_id,
            fallback: ZEXT_WRITE_FALLBACK_GROUP,
            link_report: &mut links,
            ..Default::default()
        };
        let ke = view(DATA_KEY);
        let mut bytes = payload();
        assert_eq!(
            zext_put(
                z_session_loan(self.group.sender()),
                z_view_keyexpr_loan(&ke),
                z_bytes_move(&mut bytes),
                &delivered_put_options(),
                &ext,
            ),
            Z_OK,
            "a put addressed to a member is taken"
        );
        (links.count, entries[0].outcome) == (1, ZEXT_SEND_SENT)
    }

    /// Undeclare the publisher and close the pair as `close_group` does.
    unsafe fn close(self) -> (bool, bool) {
        let Self {
            group,
            mut publisher,
            ..
        } = self;
        assert_eq!(
            z_undeclare_publisher(z_publisher_move(&mut publisher)),
            Z_OK
        );
        close_group(group)
    }
}

/// State the policy under which a member holds the frame its full group socket refused.
#[cfg(all(
    feature = "multicast-transport",
    feature = "multicast-send-hold",
    feature = "config-policy"
))]
unsafe fn hold_group_sends(config: &mut wz_capi_pico::z_owned_config_t) {
    state_policy(config, c"multicast-send-hold", c"on");
}

/// Put on the group while the sending member's socket is full, so that it refuses the put's frame,
/// and then give the socket room and say so: the frame was held, and leaves once the socket has
/// room, which the receiving member's hearing it is the control of.
#[cfg(all(
    feature = "multicast-transport",
    feature = "multicast-send-hold",
    feature = "config-policy"
))]
unsafe fn group_send_held(group: &GroupPair) {
    let counts = &group.counts;
    let heard = counts.heard.load(Ordering::SeqCst);
    let (_, refused) = group.refused();
    group.fill_senders_socket();
    let mut bytes = payload();
    assert_eq!(
        pipe_pair::put(group.sender(), &mut bytes),
        Z_OK,
        "a put on the full group is taken"
    );
    assert!(
        wait_for(WAIT_BOUND, || group.refused().1 > refused),
        "the full socket was not offered the put's frame within {WAIT_BOUND:?}"
    );
    assert_eq!(
        counts.heard.load(Ordering::SeqCst),
        heard,
        "a frame the full socket refused did not leave"
    );
    group.free_senders_socket();
    assert!(
        wait_for(WAIT_BOUND, || counts.heard.load(Ordering::SeqCst) > heard),
        "the held frame did not leave within {WAIT_BOUND:?} of the socket's room"
    );
}

/// Join `ROW_GROUP` by a group row of the config, beside what its listen key joins.
#[cfg(feature = "session-groups")]
unsafe fn join_row_group(config: &mut wz_capi_pico::z_owned_config_t) {
    assert_eq!(
        wz_capi_pico::session_groups::zext_config_group(
            wz_capi_pico::z_config_loan_mut(config),
            std::ptr::null(),
            pipe_pair::ROW_GROUP.as_ptr(),
            std::ptr::null(),
        ),
        Z_OK,
        "the config holds the group's row"
    );
}

/// A sending member in `GROUP` by its listen key and in `ROW_GROUP` by a row, and a receiving
/// member in `ROW_GROUP` alone: a put is heard only across the row's group.
#[cfg(feature = "session-groups")]
unsafe fn open_group_rows() -> GroupPair {
    let in_both = pipe_pair::Joining {
        listen: Some(pipe_pair::GROUP),
        shape: join_row_group,
    };
    let in_the_row_group = pipe_pair::Joining {
        listen: Some(pipe_pair::ROW_GROUP),
        shape: pipe_pair::unshaped,
    };
    GroupPair::open_joining(&in_the_row_group, &in_both)
}

/// A put heard across the row's group, which carried it.
#[cfg(feature = "session-groups")]
unsafe fn group_row_put_and_hear(group: &GroupPair) {
    let carried = group.carried_on_row();
    group_put_and_hear(group);
    assert!(
        group.carried_on_row() > carried,
        "the put the receiving member heard crossed the row's group"
    );
}

/// The id every node of the shared pair's deployment names `DATA_KEY` by. Synthetic.
#[cfg(feature = "shared-key-ids")]
const SHARED_ID: u16 = 40;

/// Hand a config of the shared pair the dictionary and state the pipe's endpoint `shared`, so
/// what either session sends over it names `DATA_KEY` by its id, with no declaration first.
#[cfg(feature = "shared-key-ids")]
#[cfg(feature = "link-tcp")]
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

/// State the pipe's endpoint `literal` in a config, so what its session sends over it names every
/// key whole, a declared one among them.
#[cfg(feature = "key-wire-forms")]
#[cfg(feature = "link-tcp")]
unsafe fn state_keys_named_whole(config: &mut wz_capi_pico::z_owned_config_t) {
    assert_eq!(
        wz_capi_pico::key_ids::zext_config_set_key_wire_form(
            wz_capi_pico::z_config_loan_mut(config),
            pipe_pair::LISTEN.as_ptr(),
            c"literal".as_ptr()
        ),
        Z_OK,
        "the pipe's endpoint names its keys whole"
    );
}

/// Declare the key `pair`'s listener hears from its dialler, put by the declared key, wait for the
/// listener to hear it, and retract the key.
#[cfg(feature = "key-wire-forms")]
unsafe fn put_by_a_declared_key(pair: &Pair) {
    let ke = view(DATA_KEY);
    let session = z_session_loan(pair.dialler());
    let mut declared: z_owned_keyexpr_t = std::mem::zeroed();
    assert_eq!(
        z_declare_keyexpr(session, &mut declared, z_view_keyexpr_loan(&ke)),
        Z_OK,
        "a key expression is declared"
    );
    let counts = &pair.counts;
    let heard = counts.heard.load(Ordering::SeqCst);
    let mut bytes = payload();
    let mut options: z_put_options_t = std::mem::zeroed();
    z_put_options_default(&mut options);
    options.congestion_control = CONGESTION_BLOCK;
    assert_eq!(
        z_put(
            session,
            wz_capi_pico::z_keyexpr_loan(&declared),
            z_bytes_move(&mut bytes),
            &options,
        ),
        Z_OK,
        "a put is taken"
    );
    assert!(
        wait_for(WAIT_BOUND, || counts.heard.load(Ordering::SeqCst) > heard),
        "a put by a key named whole did not cross within {WAIT_BOUND:?}"
    );
    assert_eq!(
        z_undeclare_keyexpr(session, z_keyexpr_move(&mut declared)),
        Z_OK,
        "a key expression is undeclared"
    );
}

/// The document both sessions of the protected pair open with: one node, which publishes the key
/// the listener hears and subscribes to it, under a profile of a three-byte header, so the
/// dialler's put is the frame that protects it and the listener judges that frame before its
/// subscriber is handed it. The programs' pipe carries the links. Synthetic.
#[cfg(feature = "config-e2e")]
const E2E_DOCUMENT: &CStr = c"{ zext: { transport: 'application', e2e: { node: 'node', catalog: {
  nodes: [{name: 'node'}],
  e2e_profiles: {
    ev: {name: 'ev',
         fields: [{name: 'crc', bytes: 1}, {name: 'counter', bytes: 1}, {name: 'length', bytes: 1}],
         crc: {field: 'crc', width: 8, poly: '0x2F', init: '0xFF', refin: false, refout: false,
               xorout: '0x00', cover: ['counter', 'length', '@payload']},
         length: {field: 'length', counts: 'frame'},
         counter: {field: 'counter', max_gap: 2, timeout_ms: 0},
         frame: {max_bytes: 128}},
  },
  messages: [
    {key_expr: 'faults/data', id: 1, publishers: ['node'], subscribers: ['node'],
     protection: {profile: 'ev', values: {}}},
  ],
} } } }";

/// Hand a config of the protected pair the document that states the protection of `DATA_KEY`.
#[cfg(feature = "config-e2e")]
unsafe fn state_e2e(config: &mut wz_capi_pico::z_owned_config_t) {
    use wz_capi_pico::config_policy::zext_config_apply_document;
    assert_eq!(
        zext_config_apply_document(
            wz_capi_pico::z_config_loan_mut(config),
            E2E_DOCUMENT.as_ptr()
        ),
        Z_OK,
        "the config takes the document that protects the key"
    );
}

/// Put from `pair`'s dialler on the key its listener hears and wait for the listener to hear it.
#[cfg(any(
    feature = "shared-key-ids",
    all(feature = "config-policy", feature = "key-set-closed"),
    feature = "object-pool-region",
    feature = "link-settings",
    feature = "tx-expiry-run",
    feature = "config-e2e"
))]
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

/// Two sessions over the host's sockets on the loopback, the listening one's subscriber counting
/// what it hears: a link carried by the system's sockets, where the pipe pair's links are the
/// program's transport. The TCP pair's, the UDP pair's, the TLS pair's and that of a dialler the
/// program drives.
#[cfg(any(
    feature = "link-tcp",
    all(feature = "link-udp", feature = "udp-listen"),
    feature = "tls-mbedtls",
    all(
        feature = "config-drive",
        feature = "session-step",
        feature = "multi-thread"
    )
))]
struct SocketPair {
    counts: std::sync::Arc<pipe_pair::Counts>,
    listener: wz_capi_pico::z_owned_session_t,
    subscriber: wz_capi_pico::z_owned_subscriber_t,
    dialler: wz_capi_pico::z_owned_session_t,
    /// Whether the program drives the dialler, which then moves only when the program steps it.
    #[cfg(all(
        feature = "config-drive",
        feature = "session-step",
        feature = "multi-thread"
    ))]
    driven: bool,
}

/// What a config of a socket pair's session is given besides its endpoint.
#[cfg(any(
    feature = "link-tcp",
    all(feature = "link-udp", feature = "udp-listen"),
    feature = "tls-mbedtls",
    all(
        feature = "config-drive",
        feature = "session-step",
        feature = "multi-thread"
    )
))]
type Given<'a> = &'a dyn Fn(&mut wz_capi_pico::z_owned_config_t);

#[cfg(any(
    feature = "link-tcp",
    all(feature = "link-udp", feature = "udp-listen"),
    feature = "tls-mbedtls",
    all(
        feature = "config-drive",
        feature = "session-step",
        feature = "multi-thread"
    )
))]
impl SocketPair {
    /// The listener on `endpoint`, its config given `listening` and its subscriber
    /// declared, and the dialler, its config given `dialling`, opened until a put of the
    /// dialler's is heard: the route is made before any round.
    unsafe fn open(endpoint: &CStr, listening: Given, dialling: Given, driven: bool) -> Self {
        let counts = std::sync::Arc::new(pipe_pair::Counts::default());
        let listener = Self::session(wz_capi_pico::Z_CONFIG_LISTEN_KEY, endpoint, listening);
        let mut closure = pipe_pair::sample_closure(&counts);
        let mut subscriber: wz_capi_pico::z_owned_subscriber_t = std::mem::zeroed();
        assert_eq!(
            pipe_pair::declare_subscriber(&listener, DATA_KEY, &mut closure, &mut subscriber),
            Z_OK,
            "the listener over {endpoint:?} declares its subscriber"
        );
        let dialler = Self::session(wz_capi_pico::Z_CONFIG_CONNECT_KEY, endpoint, dialling);
        let pair = Self {
            counts,
            listener,
            subscriber,
            dialler,
            #[cfg(all(
                feature = "config-drive",
                feature = "session-step",
                feature = "multi-thread"
            ))]
            driven,
        };
        #[cfg(not(all(
            feature = "config-drive",
            feature = "session-step",
            feature = "multi-thread"
        )))]
        assert!(
            !driven,
            "a build without the program's drive drives no dialler"
        );
        let deadline = std::time::Instant::now() + WAIT_BOUND;
        let heard = pair.counts.heard.load(Ordering::SeqCst);
        while pair.counts.heard.load(Ordering::SeqCst) == heard {
            assert!(
                std::time::Instant::now() < deadline,
                "no put crossed {endpoint:?} within {WAIT_BOUND:?}"
            );
            let mut bytes = payload();
            let _ = put(&pair.dialler, &mut bytes);
            pair.idle(Duration::from_millis(10));
        }
        pair
    }

    /// Let `span` pass, the dialler stepped through it when the program drives it.
    unsafe fn idle(&self, span: Duration) {
        #[cfg(all(
            feature = "config-drive",
            feature = "session-step",
            feature = "multi-thread"
        ))]
        if self.driven {
            use wz_capi_pico::session_step::{zext_session_step, zext_session_step_report_t};
            let mut report = zext_session_step_report_t::default();
            let millis = u32::try_from(span.as_millis()).unwrap_or(u32::MAX);
            assert_eq!(
                zext_session_step(z_session_loan(&self.dialler), millis, &mut report),
                Z_OK,
                "the driven dialler is stepped"
            );
            return;
        }
        std::thread::sleep(span);
    }

    /// A session whose config states `endpoint` under `key` and is given `given`.
    unsafe fn session(key: u8, endpoint: &CStr, given: Given) -> wz_capi_pico::z_owned_session_t {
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
        given(&mut config);
        let mut session: z_owned_session_t = std::mem::zeroed();
        assert_eq!(
            z_open(&mut session, z_config_move(&mut config), std::ptr::null()),
            Z_OK,
            "a session opens on {endpoint:?}"
        );
        session
    }

    /// Put from the dialler and wait for the listener to hear it, the dialler stepped meanwhile
    /// when the program drives it.
    unsafe fn put_and_hear(&self) {
        let counts = &self.counts;
        let heard = counts.heard.load(Ordering::SeqCst);
        let mut bytes = payload();
        assert_eq!(
            put_delivered(&self.dialler, &mut bytes),
            Z_OK,
            "a put is taken"
        );
        #[cfg(all(
            feature = "config-drive",
            feature = "session-step",
            feature = "multi-thread"
        ))]
        if self.driven {
            step_until(&self.dialler, || {
                counts.heard.load(Ordering::SeqCst) > heard
            });
            return;
        }
        assert!(
            wait_for(WAIT_BOUND, || counts.heard.load(Ordering::SeqCst) > heard),
            "a put over the system's sockets did not cross within {WAIT_BOUND:?}"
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
            ..
        } = self;
        pipe_pair::close(dialler);
        wz_capi_pico::z_undeclare_subscriber(wz_capi_pico::z_subscriber_move(&mut subscriber));
        pipe_pair::close(listener);
        (closures_dropped(&counts), true)
    }
}

/// The records the program's log sink of `Stage::LogSink` was handed.
#[cfg(feature = "log-sink")]
static LOGGED: AtomicUsize = AtomicUsize::new(0);

/// The times that sink was let go of.
#[cfg(feature = "log-sink")]
static LOG_SINKS_DROPPED: AtomicUsize = AtomicUsize::new(0);

/// Where the records of the `log-sink` family are written.
#[cfg(feature = "log-sink")]
const LOG_TARGET: &str = "no-heap";

#[cfg(feature = "log-sink")]
unsafe extern "C" fn count_record(
    _context: *mut std::ffi::c_void,
    _record: *const wz_capi_pico::log_sink::zext_log_record_t,
) {
    LOGGED.fetch_add(1, Ordering::SeqCst);
}

#[cfg(feature = "log-sink")]
unsafe extern "C" fn count_sink_dropped(_context: *mut std::ffi::c_void) {
    LOG_SINKS_DROPPED.fetch_add(1, Ordering::SeqCst);
}

/// The pipe pair, opened with the library's log handed to a sink of the program's at warnings.
#[cfg(feature = "log-sink")]
unsafe fn open_logging() -> Pair {
    use wz_capi_pico::log_sink::{
        zext_log_set_callback, zext_log_set_level, zext_log_sink_t, ZEXT_LOG_LEVEL_WARN,
    };
    let sink = zext_log_sink_t {
        struct_size: std::mem::size_of::<zext_log_sink_t>(),
        context: std::ptr::null_mut(),
        write: Some(count_record),
        drop: Some(count_sink_dropped),
    };
    assert_eq!(zext_log_set_callback(&sink), Z_OK, "the sink is set");
    assert_eq!(
        zext_log_set_level(ZEXT_LOG_LEVEL_WARN),
        Z_OK,
        "the level is set"
    );
    Pair::open(true)
}

/// Write a warning and hand on what the log holds: the sink is handed the record, here or by a
/// session's thread that hands it on first.
#[cfg(feature = "log-sink")]
fn log_and_hand_on() {
    let logged = LOGGED.load(Ordering::SeqCst);
    wz_session_core::diag_warn!(target: LOG_TARGET, "record {}", logged);
    wz_session_core::diag::flush();
    assert!(
        wait_for(WAIT_BOUND, || LOGGED.load(Ordering::SeqCst) > logged),
        "the sink was not handed the record within {WAIT_BOUND:?}"
    );
}

/// Close the pair, then set no sink: whether the pair's closures were dropped and the sink was
/// let go of once.
#[cfg(feature = "log-sink")]
unsafe fn close_logging(pair: Pair) -> (bool, bool) {
    let dropped = LOG_SINKS_DROPPED.load(Ordering::SeqCst);
    let (closures, transports) = pair.close();
    assert_eq!(
        wz_capi_pico::log_sink::zext_log_set_callback(std::ptr::null()),
        Z_OK,
        "no sink is set"
    );
    (
        closures,
        transports && LOG_SINKS_DROPPED.load(Ordering::SeqCst) == dropped + 1,
    )
}

/// A config given nothing besides its endpoint.
#[cfg(any(
    feature = "link-tcp",
    all(feature = "link-udp", feature = "udp-listen"),
    all(
        feature = "config-drive",
        feature = "session-step",
        feature = "multi-thread"
    )
))]
fn nothing_given(_config: &mut wz_capi_pico::z_owned_config_t) {}

/// A loopback endpoint of `scheme` on a free port.
#[cfg(any(
    feature = "link-tcp",
    all(feature = "link-udp", feature = "udp-listen"),
    feature = "tls-mbedtls",
    all(
        feature = "config-drive",
        feature = "session-step",
        feature = "multi-thread"
    )
))]
fn loopback(scheme: &str) -> std::ffi::CString {
    std::ffi::CString::new(format!(
        "{scheme}/127.0.0.1:{}",
        wz_host_test_support::free_port()
    ))
    .expect("no NUL in an endpoint")
}

/// Two sessions over UDP on the loopback.
#[cfg(all(feature = "link-udp", feature = "udp-listen"))]
unsafe fn open_udp() -> SocketPair {
    SocketPair::open(&loopback("udp"), &nothing_given, &nothing_given, false)
}

/// Two sessions over TCP on the loopback.
#[cfg(feature = "link-tcp")]
unsafe fn open_tcp() -> SocketPair {
    SocketPair::open(&loopback("tcp"), &nothing_given, &nothing_given, false)
}

/// Two sessions over TLS on the loopback: the listener presents the fixture's certificate for
/// `localhost`, which the dialler trusts, the name left unchecked as the address is dialled.
#[cfg(feature = "tls-mbedtls")]
unsafe fn open_tls() -> SocketPair {
    open_tls_with(&|_| {})
}

/// As `open_tls`, each session's config given `given` besides.
#[cfg(feature = "tls-mbedtls")]
unsafe fn open_tls_with(given: Given) -> SocketPair {
    use base64::Engine;
    use wz_capi_pico::{
        z_config_loan_mut, zp_config_insert, Z_CONFIG_TLS_LISTEN_CERTIFICATE_BASE64_KEY,
        Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_BASE64_KEY, Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY,
        Z_CONFIG_TLS_VERIFY_NAME_ON_CONNECT_KEY,
    };
    let (cert, key) = wz_host_test_support::localhost_cert_key_pem();
    let base64 = |pem: &str| {
        std::ffi::CString::new(base64::engine::general_purpose::STANDARD.encode(pem))
            .expect("no NUL in base64")
    };
    let (cert, key) = (base64(&cert), base64(&key));
    let insert = |config: &mut wz_capi_pico::z_owned_config_t, key: u8, value: &CStr| {
        assert_eq!(
            zp_config_insert(z_config_loan_mut(config), key, value.as_ptr()),
            Z_OK
        );
    };
    let listening = |config: &mut wz_capi_pico::z_owned_config_t| {
        insert(config, Z_CONFIG_TLS_LISTEN_CERTIFICATE_BASE64_KEY, &cert);
        insert(config, Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_BASE64_KEY, &key);
        given(config);
    };
    let dialling = |config: &mut wz_capi_pico::z_owned_config_t| {
        insert(config, Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY, &cert);
        insert(config, Z_CONFIG_TLS_VERIFY_NAME_ON_CONNECT_KEY, c"false");
        given(config);
    };
    SocketPair::open(&loopback("tls"), &listening, &dialling, false)
}

/// Two sessions over DTLS on the loopback, each end's endpoint stating the same pre-shared key.
#[cfg(feature = "link-dtls")]
unsafe fn open_dtls() -> SocketPair {
    let bare = loopback("dtls");
    let keyed = std::ffi::CString::new(format!(
        "{}#psk=000102030405060708090a0b0c0d0e0f;psk_identity=no-heap",
        bare.to_str().expect("an endpoint of ASCII")
    ))
    .expect("no NUL in an endpoint");
    SocketPair::open(&keyed, &|_| {}, &|_| {}, false)
}

/// The links read by `read_link_answers` that named a NIC of theirs and their peer's certificate.
#[cfg(all(
    feature = "link-accessors",
    feature = "link-tls",
    feature = "tls-mbedtls"
))]
static LINKS_ANSWERED: AtomicUsize = AtomicUsize::new(0);

/// Read all a link answers of itself, the copies it makes dropped.
#[cfg(all(
    feature = "link-accessors",
    feature = "link-tls",
    feature = "tls-mbedtls"
))]
unsafe extern "C" fn on_link_answers(
    link: *mut wz_capi_pico::connectivity::z_loaned_link_t,
    _context: *mut std::ffi::c_void,
) {
    use wz_capi_pico::connectivity::{
        z_link_auth_identifier, z_link_group, z_link_interfaces, z_link_priorities,
        z_link_reliability,
    };
    use wz_capi_pico::string_array::{
        z_owned_string_array_t, z_string_array_drop, z_string_array_is_empty, z_string_array_loan,
        z_string_array_move,
    };
    use wz_capi_pico::{z_internal_string_check, z_owned_string_t, z_string_drop, z_string_move};
    let mut names: z_owned_string_array_t = std::mem::zeroed();
    z_link_interfaces(link, &mut names);
    let on_a_nic = !z_string_array_is_empty(z_string_array_loan(&names));
    z_string_array_drop(z_string_array_move(&mut names));
    let mut text: z_owned_string_t = std::mem::zeroed();
    z_link_auth_identifier(link, &mut text);
    let certified = z_internal_string_check(&text);
    z_string_drop(z_string_move(&mut text));
    z_link_group(link, &mut text);
    z_string_drop(z_string_move(&mut text));
    let (mut least, mut most) = (0u8, 0u8);
    z_link_priorities(link, &mut least, &mut most);
    let mut reliability = 0;
    let reliable = z_link_reliability(link, &mut reliability);
    if on_a_nic && certified && reliable {
        LINKS_ANSWERED.fetch_add(1, Ordering::SeqCst);
    }
}

/// Walk the dialling session's links, each asked all it answers of itself.
#[cfg(all(
    feature = "link-accessors",
    feature = "link-tls",
    feature = "tls-mbedtls"
))]
unsafe fn read_link_answers(pair: &SocketPair) {
    use wz_capi_pico::connectivity::{
        z_closure_link, z_closure_link_move, z_info_links, z_owned_closure_link_t,
    };
    let answered = LINKS_ANSWERED.load(Ordering::SeqCst);
    let mut closure: z_owned_closure_link_t = std::mem::zeroed();
    assert_eq!(
        z_closure_link(
            &mut closure,
            Some(on_link_answers),
            None,
            std::ptr::null_mut()
        ),
        Z_OK
    );
    assert_eq!(
        z_info_links(
            z_session_loan(&pair.dialler),
            z_closure_link_move(&mut closure),
            std::ptr::null_mut()
        ),
        Z_OK,
        "the dialling session's links are walked"
    );
    assert_eq!(
        LINKS_ANSWERED.load(Ordering::SeqCst),
        answered + 1,
        "the one link names its NIC, its peer's certificate and its reliability"
    );
}

/// What the sessions of `Stage::LocalDelivery` are opened with: the policies under which a
/// session's own put and get reach its own subscribers and queryables.
#[cfg(all(
    feature = "config-policy",
    feature = "locality-options-sub",
    feature = "locality-options-query"
))]
unsafe fn state_local_delivery(config: &mut wz_capi_pico::z_owned_config_t) {
    state_policy(config, c"local-subscriber", c"on");
    state_policy(config, c"local-queryable", c"on");
}

/// Put from the listening session to its own subscriber alone, which hears it inside the call, and
/// ask its own queryable alone, until the get's end.
#[cfg(all(
    feature = "config-policy",
    feature = "locality-options-sub",
    feature = "locality-options-query"
))]
unsafe fn deliver_to_itself(pair: &Pair) {
    use wz_capi_pico::locality::Z_LOCALITY_SESSION_LOCAL;
    let counts = &pair.counts;
    let heard = counts.heard.load(Ordering::SeqCst);
    let ke = view(DATA_KEY);
    let mut bytes = payload();
    let mut options: z_put_options_t = std::mem::zeroed();
    z_put_options_default(&mut options);
    options.allowed_destination = Z_LOCALITY_SESSION_LOCAL;
    assert_eq!(
        z_put(
            z_session_loan(pair.listener()),
            z_view_keyexpr_loan(&ke),
            z_bytes_move(&mut bytes),
            &options,
        ),
        Z_OK,
        "a put to the session's own subscribers is taken"
    );
    assert!(
        counts.heard.load(Ordering::SeqCst) > heard,
        "the session's own subscriber hears its put inside the call"
    );
    let replies = counts.replies.load(Ordering::SeqCst);
    let over = counts.gets_over.load(Ordering::SeqCst);
    let ke = view(pipe_pair::ASK_KEY);
    let mut closure = reply_closure(counts);
    let mut options: wz_capi_pico::z_get_options_t = std::mem::zeroed();
    wz_capi_pico::z_get_options_default(&mut options);
    options.timeout_ms = pipe_pair::GET_TIMEOUT_MS;
    options.allowed_destination = Z_LOCALITY_SESSION_LOCAL;
    assert_eq!(
        wz_capi_pico::z_get(
            z_session_loan(pair.listener()),
            z_view_keyexpr_loan(&ke),
            std::ptr::null(),
            wz_capi_pico::z_closure_reply_move(&mut closure),
            &mut options,
        ),
        Z_OK,
        "a get of the session's own queryables is taken"
    );
    assert!(
        wait_for(WAIT_BOUND, || counts.gets_over.load(Ordering::SeqCst)
            > over),
        "a get of the session's own queryable did not end within {WAIT_BOUND:?}"
    );
    assert!(
        counts.replies.load(Ordering::SeqCst) > replies,
        "the session's own queryable answers"
    );
}

/// Two sessions over TLS whose policies turn on every behaviour of wz's own the build carries.
#[cfg(all(feature = "config-policy", feature = "tls-mbedtls"))]
unsafe fn open_behaved_tls() -> SocketPair {
    open_tls_with(&|config| behaviours(config))
}

/// How long a put waits for room before the link it waits on is taken to be full: far past the
/// time a put with room takes.
#[cfg(all(
    feature = "tls-mbedtls",
    feature = "session-step",
    feature = "multi-thread"
))]
const STALLED: Duration = Duration::from_millis(20);

/// What the putting thread of `TlsHeld` shares with the rounds.
#[cfg(all(
    feature = "tls-mbedtls",
    feature = "session-step",
    feature = "multi-thread"
))]
struct Feed {
    /// The puts the dialler took.
    taken: AtomicUsize,
    /// Whether the thread is to stop putting.
    quit: AtomicBool,
    /// Whether it stopped.
    stopped: AtomicBool,
    /// What each put carries: as much as one batch of the build holds.
    batch: Vec<u8>,
}

/// Two sessions over TLS, the listening one's read task stopped so that it reads only when a round
/// steps it, and a thread of the dialler's that puts without end, each put waiting for room: the
/// link stays full, so the record each put seals is held until a step of the listener makes room.
#[cfg(all(
    feature = "tls-mbedtls",
    feature = "session-step",
    feature = "multi-thread"
))]
struct TlsHeld {
    /// Boxed: the putting thread holds the dialling session's address, which then stays where it
    /// is as the stage moves.
    pair: Box<SocketPair>,
    feed: std::sync::Arc<Feed>,
    putter: Option<std::thread::JoinHandle<()>>,
}

#[cfg(all(
    feature = "tls-mbedtls",
    feature = "session-step",
    feature = "multi-thread"
))]
impl TlsHeld {
    unsafe fn open() -> Self {
        let mut pair = Box::new(open_tls());
        assert_eq!(
            wz_capi_pico::zp_stop_read_task(wz_capi_pico::z_session_loan_mut(&mut pair.listener)),
            Z_OK,
            "the listening session's read task stops"
        );
        let batch_len =
            wz_session_core::caps::PICO_UNICAST_BATCH_BYTES.saturating_sub(BATCH_HEADROOM);
        assert!(batch_len > 0, "the build's batch leaves room for a payload");
        let feed = std::sync::Arc::new(Feed {
            taken: AtomicUsize::new(0),
            quit: AtomicBool::new(false),
            stopped: AtomicBool::new(false),
            batch: vec![0x5A; batch_len],
        });
        let dialler = &pair.dialler as *const wz_capi_pico::z_owned_session_t as usize;
        let putter = std::thread::Builder::new()
            .name("tls-held-putter".into())
            .spawn({
                let feed = std::sync::Arc::clone(&feed);
                move || feed_puts(&feed, dialler)
            })
            .expect("the putting thread starts");
        // The thread's own start takes a block of the heap for its name, which is no part of what
        // the rounds are counted for: past its first put it has taken it.
        assert!(
            wait_for(WAIT_BOUND, || feed.taken.load(Ordering::SeqCst) > 0),
            "the putting thread took no put within {WAIT_BOUND:?}"
        );
        Self {
            pair,
            feed,
            putter: Some(putter),
        }
    }

    /// One round: the thread's put waits on the full link, its record held, and the listener is
    /// stepped until that put's record has left and the listener heard a put.
    unsafe fn read_held(&self) {
        let counts = &self.pair.counts;
        let feed = &*self.feed;
        let deadline = std::time::Instant::now() + WAIT_BOUND;
        let (mut seen, mut since) = (feed.taken.load(Ordering::SeqCst), std::time::Instant::now());
        while since.elapsed() < STALLED {
            std::thread::sleep(Duration::from_millis(1));
            let now = feed.taken.load(Ordering::SeqCst);
            if now != seen {
                (seen, since) = (now, std::time::Instant::now());
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the puts did not fill the link within {WAIT_BOUND:?}"
            );
        }
        let heard = counts.heard.load(Ordering::SeqCst);
        step_until(&self.pair.listener, || {
            feed.taken.load(Ordering::SeqCst) > seen && counts.heard.load(Ordering::SeqCst) > heard
        });
    }

    /// Stop the putting thread, the listener stepped until the put it waits in is taken, then
    /// close both sessions.
    unsafe fn close(mut self) -> (bool, bool) {
        let feed = std::sync::Arc::clone(&self.feed);
        feed.quit.store(true, Ordering::SeqCst);
        step_until(&self.pair.listener, || feed.stopped.load(Ordering::SeqCst));
        if let Some(putter) = self.putter.take() {
            putter.join().expect("the putting thread ends");
        }
        (*self.pair).close()
    }
}

/// The putting thread of `TlsHeld`: put `Feed::batch` from the dialler at `dialler`, each put
/// waiting for room, until it is told to stop.
#[cfg(all(
    feature = "tls-mbedtls",
    feature = "session-step",
    feature = "multi-thread"
))]
fn feed_puts(feed: &Feed, dialler: usize) {
    while !feed.quit.load(Ordering::SeqCst) {
        // SAFETY: the dialler lives in the box `TlsHeld` holds its pair in, and `TlsHeld` joins
        // this thread before it closes the dialler.
        unsafe {
            let dialler = &*(dialler as *const wz_capi_pico::z_owned_session_t);
            let mut bytes: z_owned_bytes_t = std::mem::zeroed();
            assert_eq!(
                z_bytes_copy_from_buf(&mut bytes, feed.batch.as_ptr(), feed.batch.len()),
                Z_OK
            );
            assert_eq!(
                put_delivered(dialler, &mut bytes),
                Z_OK,
                "a put waiting for room on the link is taken"
            );
        }
        feed.taken.fetch_add(1, Ordering::SeqCst);
    }
    feed.stopped.store(true, Ordering::SeqCst);
}

/// Two sessions over TCP on the loopback, the dialler driven by the program's steps on this
/// thread, which opened it and is its drive thread.
#[cfg(all(
    feature = "config-drive",
    feature = "session-step",
    feature = "multi-thread"
))]
unsafe fn open_driven() -> SocketPair {
    let driven = |config: &mut wz_capi_pico::z_owned_config_t| {
        use wz_capi_pico::drive_mode::{zext_config_set_drive, ZEXT_DRIVE_APPLICATION};
        assert_eq!(
            zext_config_set_drive(
                wz_capi_pico::z_config_loan_mut(config),
                ZEXT_DRIVE_APPLICATION
            ),
            Z_OK,
            "the dialler is driven by the program"
        );
    };
    SocketPair::open(&loopback("tcp"), &nothing_given, &driven, true)
}

/// The program's time the time base pairs' sessions run on, in nanoseconds: it moves only when a
/// round moves it.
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

/// How many times the sessions drew from the program's source (`program_fill`).
#[cfg(all(
    feature = "entropy-source",
    feature = "accept-cookie",
    feature = "config-policy",
    feature = "lease-expiry-close",
    feature = "time-base",
    feature = "link-facts"
))]
static PROGRAM_DRAWS: AtomicUsize = AtomicUsize::new(0);

/// The program's fill: bytes no two draws share, the draw's count spread over them.
#[cfg(all(
    feature = "entropy-source",
    feature = "accept-cookie",
    feature = "config-policy",
    feature = "lease-expiry-close",
    feature = "time-base",
    feature = "link-facts"
))]
unsafe extern "C" fn program_fill(
    _context: *mut std::ffi::c_void,
    buf: *mut u8,
    len: usize,
) -> wz_capi_pico::ZResult {
    let drawn = PROGRAM_DRAWS.fetch_add(1, Ordering::SeqCst) as u64 + 1;
    for (at, byte) in std::slice::from_raw_parts_mut(buf, len)
        .iter_mut()
        .enumerate()
    {
        let mixed = (drawn << 8 | at as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        *byte = (mixed >> 56) as u8;
    }
    Z_OK
}

/// Hand a config a source of random bytes the program supplies, which the listener's stateless
/// handshake draws its cookie from.
#[cfg(all(
    feature = "entropy-source",
    feature = "accept-cookie",
    feature = "config-policy",
    feature = "lease-expiry-close",
    feature = "time-base",
    feature = "link-facts"
))]
unsafe fn on_the_programs_entropy(config: &mut wz_capi_pico::z_owned_config_t) {
    use wz_capi_pico::entropy::{
        zext_config_set_entropy, zext_entropy_drop, zext_entropy_loan, zext_entropy_move,
        zext_entropy_new, zext_entropy_storage_t, zext_entropy_t, zext_owned_entropy_t,
    };
    let calls = zext_entropy_t {
        struct_size: core::mem::size_of::<zext_entropy_t>(),
        context: std::ptr::null_mut(),
        fill: Some(program_fill),
        drop: None,
    };
    // The source lies past the sessions, in a storage the test never takes back, made before
    // the open as the program's own memory is.
    let storage: &mut zext_entropy_storage_t = Box::leak(Box::new(std::mem::zeroed()));
    let mut entropy: zext_owned_entropy_t = std::mem::zeroed();
    assert_eq!(zext_entropy_new(&mut entropy, storage, &calls), Z_OK);
    assert_eq!(
        zext_config_set_entropy(
            wz_capi_pico::z_config_loan_mut(config),
            zext_entropy_loan(&entropy)
        ),
        Z_OK,
        "the config takes the program's source"
    );
    zext_entropy_drop(zext_entropy_move(&mut entropy));
}

/// What the sessions of `Stage::BehavedLeaseExpiry` are opened with: the pair's time base, every
/// behaviour on (`behaved_config`) and, in a build whose listener draws its cookies from one, a
/// source of random bytes the program supplies.
#[cfg(all(
    feature = "lease-expiry-close",
    feature = "time-base",
    feature = "link-facts",
    feature = "config-policy"
))]
unsafe fn behaved_on_the_pairs_time_base(config: &mut wz_capi_pico::z_owned_config_t) {
    on_the_pairs_time_base(config);
    behaved_config(config);
    #[cfg(all(feature = "entropy-source", feature = "accept-cookie"))]
    on_the_programs_entropy(config);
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
    #[cfg(feature = "link-tcp")]
    unsafe fn open() -> Self {
        Self::open_with(on_the_pairs_time_base)
    }

    /// As `open`, each session's config handed `shape`, which hands it the pair's time base
    /// (`on_the_pairs_time_base`).
    #[cfg(feature = "link-tcp")]
    unsafe fn open_with(shape: pipe_pair::Shape) -> Self {
        Self::open_over(|| Pair::open_shaped(true, shape))
    }

    /// The time base, and the pair `open` opens on it: its configs are handed the time base
    /// (`on_the_pairs_time_base`) while `open` runs.
    unsafe fn open_over(open: impl FnOnce() -> Pair) -> Self {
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
            zext_time_base_new(
                &mut *time_base,
                Box::leak(Box::new(
                    wz_capi_pico::time_base::zext_time_base_storage_t::new()
                )),
                &calls
            ),
            Z_OK,
            "the program's time base is made"
        );
        PAIR_TIME_BASE.store(&mut *time_base, Ordering::SeqCst);
        let pair = open();
        PAIR_TIME_BASE.store(std::ptr::null_mut(), Ordering::SeqCst);
        Self { pair, time_base }
    }

    /// One round: the program's time moves on and the program says so.
    unsafe fn advance(&self) {
        self.advance_by(PROGRAM_STEP_NS);
    }

    /// The program's time moves on by `ns` and the program says so.
    unsafe fn advance_by(&self, ns: u64) {
        use wz_capi_pico::time_base::{zext_time_base_advanced, zext_time_base_loan};
        PROGRAM_NS.fetch_add(ns, Ordering::SeqCst);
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

/// One round of the `serialize-quota` family: a run of bytes written through a serializer made
/// under the process's quota and finished into a payload, and a number serialized whole by the
/// one-value door, which writes through a serializer of its own; both payloads let go.
#[cfg(feature = "serialize-quota")]
unsafe fn serialize_quota() {
    use wz_capi_pico::{
        z_bytes_drop, ze_owned_serializer_t, ze_serialize_uint32, ze_serializer_empty,
        ze_serializer_finish, ze_serializer_loan_mut, ze_serializer_move,
        ze_serializer_serialize_buf,
    };
    const RUN: [u8; 16] = *b"sixteen bytes ok";
    let mut serializer: ze_owned_serializer_t = std::mem::zeroed();
    assert_eq!(
        ze_serializer_empty(&mut serializer),
        Z_OK,
        "a serializer is made"
    );
    assert_eq!(
        ze_serializer_serialize_buf(
            ze_serializer_loan_mut(&mut serializer),
            RUN.as_ptr(),
            RUN.len()
        ),
        Z_OK,
        "the run fits the quota"
    );
    let mut bytes: z_owned_bytes_t = std::mem::zeroed();
    ze_serializer_finish(ze_serializer_move(&mut serializer), &mut bytes);
    z_bytes_drop(z_bytes_move(&mut bytes));
    let mut one: z_owned_bytes_t = std::mem::zeroed();
    assert_eq!(
        ze_serialize_uint32(&mut one, 0x0403_0201),
        Z_OK,
        "a number is serialized whole"
    );
    z_bytes_drop(z_bytes_move(&mut one));
}

/// What the sessions of `Stage::AcceptPast` are opened with: the pair's time base, one handshake
/// of an inbound link at a time (`MAX_ACCEPT_PENDING`), and the `accept-pending-close` policy.
#[cfg(all(
    feature = "accept-pending-close",
    feature = "config-policy",
    feature = "config-limits",
    feature = "time-base"
))]
unsafe fn holding_one_handshake(config: &mut wz_capi_pico::z_owned_config_t) {
    on_the_pairs_time_base(config);
    assert_eq!(
        wz_capi_pico::zp_config_insert(
            wz_capi_pico::z_config_loan_mut(config),
            wz_capi_pico::config_limits::ZEXT_CONFIG_LIMITS_KEY,
            c"MAX_ACCEPT_PENDING=1".as_ptr()
        ),
        Z_OK,
        "the session states one handshake at a time"
    );
    state_policy(config, c"accept-pending-close", c"on");
}

/// What the session of `Stage::ListenBehind` is opened with: the pair's time base, a peer's
/// role, a listen the open does not require and tries without end, and the
/// `listen-in-background` policy, so a listen refused at the open is listened on again behind it.
#[cfg(all(
    feature = "listen-in-background",
    feature = "config-policy",
    feature = "unstable-api",
    feature = "time-base"
))]
unsafe fn listening_behind(config: &mut wz_capi_pico::z_owned_config_t) {
    use wz_capi_pico::config::{Z_CONFIG_LISTEN_EXIT_ON_FAILURE_KEY, Z_CONFIG_LISTEN_TIMEOUT_KEY};
    on_the_pairs_time_base(config);
    for (key, value) in [
        (wz_capi_pico::Z_CONFIG_MODE_KEY, c"peer"),
        (Z_CONFIG_LISTEN_TIMEOUT_KEY, c"-1"),
        (Z_CONFIG_LISTEN_EXIT_ON_FAILURE_KEY, c"false"),
    ] {
        assert_eq!(
            wz_capi_pico::zp_config_insert(
                wz_capi_pico::z_config_loan_mut(config),
                key,
                value.as_ptr()
            ),
            Z_OK,
            "the config takes {value:?} at {key:#x}"
        );
    }
    state_policy(config, c"listen-in-background", c"on");
}

/// How far a round of the `listen-in-background` family moves the program's time: the longest
/// wait between two listens of the pace zenoh-pico's backoff keeps (`RetryPace::MOST_MS`, a
/// second), so each round passes the next listen's time whatever wait the pace has reached.
#[cfg(all(
    feature = "listen-in-background",
    feature = "config-policy",
    feature = "unstable-api",
    feature = "time-base"
))]
const LISTEN_AGAIN_NS: u64 = 1_000_000_000;

#[cfg(all(
    feature = "accept-pending-close",
    feature = "config-policy",
    feature = "config-limits",
    feature = "time-base"
))]
impl TimeBasePair {
    /// The pair of `Stage::AcceptPast`, its listener holding a handshake in the one place
    /// `MAX_ACCEPT_PENDING` keeps: a link accepted beside the pair whose peer never speaks, which
    /// the program's time, standing still, never lets go. A second link, past the place, closed at
    /// once, says the first holds it.
    #[cfg(feature = "link-tcp")]
    unsafe fn open_holding_a_handshake() -> Self {
        let held = Self::open_with(holding_one_handshake);
        assert!(
            held.pair.pipe.accept_beside(),
            "the listener takes the link that holds the place"
        );
        held.close_past_the_bound();
        held
    }

    /// One round of the `accept-pending-close` family: the program hands the listener a link
    /// while the one place of its handshakes is held, and the listener takes it and closes it at
    /// once; the round ends when the program is told it closed.
    #[cfg(feature = "link-tcp")]
    unsafe fn close_past_the_bound(&self) {
        let pipe = &self.pair.pipe;
        let closed = pipe.beside_closed();
        assert!(
            pipe.accept_beside(),
            "the listener takes the link past the place"
        );
        assert!(
            wait_for(WAIT_BOUND, || pipe.beside_closed() > closed),
            "the link past MAX_ACCEPT_PENDING was not closed within {WAIT_BOUND:?}"
        );
    }
}

#[cfg(all(
    feature = "listen-in-background",
    feature = "config-policy",
    feature = "unstable-api",
    feature = "time-base"
))]
impl TimeBasePair {
    /// The listening session of `Stage::ListenBehind` alone, on the pair's time base, over a
    /// pipe that refuses its listen: its open tried the listen once and went on.
    #[cfg(feature = "link-tcp")]
    unsafe fn open_listening_behind() -> Self {
        let held = Self::open_over(|| Pair::open_refusing_listens(listening_behind));
        assert_eq!(
            held.pair.pipe.listens_refused(),
            1,
            "the open tried the listen once and went on"
        );
        held
    }

    /// One round of the `listen-in-background` family: the program's time passes the next
    /// listen's, the session listens on the locator again and the program refuses it again; the
    /// round ends when the program has refused it.
    unsafe fn listen_again(&self) {
        let pipe = &self.pair.pipe;
        let refused = pipe.listens_refused();
        self.advance_by(LISTEN_AGAIN_NS);
        assert!(
            wait_for(WAIT_BOUND, || pipe.listens_refused() > refused),
            "the session did not listen again within {WAIT_BOUND:?}"
        );
    }
}

/// How far a round of the `lease-expiry-close` family moves the program's time: an hour, past the
/// lease the measured profile states (`PICO_LEASE_MS`, ten seconds by default), so each session
/// judges its peer's lease once the word wakes it. The pico ABI judges once a lease
/// (`lease-expiry = once-a-lease`): that judgment keeps a peer heard since the last, and the
/// steps of the closing wait (`CLOSING_STEP_NS`) carry the time on to the next, which ends it.
#[cfg(all(
    feature = "lease-expiry-close",
    feature = "time-base",
    feature = "link-facts"
))]
const LEASE_PASSED_NS: u64 = 3_600_000_000_000;

/// How far the program's time moves at each look while a round of the `lease-expiry-close`
/// family waits for the link to end: the window a session in Closing waits for its peer to close
/// before it lets the link go itself (`SessionTimeouts`, `closing.timeout`, 100 ms by default).
#[cfg(all(
    feature = "lease-expiry-close",
    feature = "time-base",
    feature = "link-facts"
))]
const CLOSING_STEP_NS: u64 = 100_000_000;

/// How far the program's time moves for the dialler to dial its lost link again: past the 1000 ms
/// after which a session whose dial found no answer dials again, as zenoh-pico's client reopens
/// its session.
#[cfg(all(
    feature = "lease-expiry-close",
    feature = "time-base",
    feature = "link-facts"
))]
const REDIAL_PASSED_NS: u64 = 1_001_000_000;

/// How long a round of the `lease-expiry-close` family waits once neither session holds a link,
/// so that what the end of the link left to either read task is counted in the round.
#[cfg(all(
    feature = "lease-expiry-close",
    feature = "time-base",
    feature = "link-facts"
))]
const EXPIRY_TAIL: Duration = Duration::from_millis(10);

#[cfg(all(
    feature = "lease-expiry-close",
    feature = "time-base",
    feature = "link-facts"
))]
impl TimeBasePair {
    /// One round of `round`, a round of a lease expiry stage.
    unsafe fn run(&self, round: Round) {
        match round {
            Round::LeaseExpiryClose | Round::BehavedLinkExpire => self.expire_and_redial(),
            Round::LinkRedial => {
                uncounted(|| self.expire());
                self.redial();
            }
            Round::BehavedLinkRedial => {
                uncounted(|| self.expire());
                #[cfg(all(
                    feature = "entropy-source",
                    feature = "accept-cookie",
                    feature = "config-policy"
                ))]
                let drawn = PROGRAM_DRAWS.load(Ordering::SeqCst);
                self.redial();
                #[cfg(all(
                    feature = "entropy-source",
                    feature = "accept-cookie",
                    feature = "config-policy"
                ))]
                assert!(
                    PROGRAM_DRAWS.load(Ordering::SeqCst) > drawn,
                    "the cookie the listener answered the dial with is the program's bytes"
                );
            }
            #[cfg(all(
                feature = "peer-slots",
                feature = "config-policy",
                feature = "lease-expiry-close",
                feature = "time-base",
                feature = "link-facts"
            ))]
            Round::PeerSlots => {
                uncounted(|| self.expire());
                self.redial();
                self.put_to_the_listeners_slot();
            }
            other => unreachable!("{other:?} runs on its own stage's pair"),
        }
    }

    /// One round of the `lease-expiry-close` family: the pipe carries nothing and the program's
    /// time moves past the lease, so each session finds its peer's lease expired and writes the
    /// peer a Close, then on past the closing window, so each lets the link go; the round ends once
    /// neither session holds a link. Carried, a
    /// side's keepalive could reach the other before its lease is read, and neither would expire.
    /// The dial the dialler makes at once is refused, so the round holds the end of the link
    /// alone. Standing the link up again for the next round is not counted: the pipe carries and
    /// answers dials again, the time moves on to the redial, and a put and a get cross the new
    /// link.
    unsafe fn expire_and_redial(&self) {
        self.expire();
        uncounted(|| self.redial());
    }

    /// The link expires on both sides and ends, as a round of `lease-expiry-close` counts it.
    unsafe fn expire(&self) {
        let pipe = &self.pair.pipe;
        pipe.mute(true);
        pipe.refuse_dials(true);
        self.advance_by(LEASE_PASSED_NS);
        // A session that wrote its Close lets the link go once its closing window has passed on
        // the same clock, which the program moves on until both have.
        let ended = wait_for(WAIT_BOUND, || {
            let ended = !pipe.paired() && self.links_up() == (0, 0);
            if !ended {
                self.advance_by(CLOSING_STEP_NS);
            }
            ended
        });
        assert!(
            ended,
            "the expired link did not end within {WAIT_BOUND:?}: paired {}, links up {:?}, \
             sends carried nowhere {:?}, program time {} ns",
            pipe.paired(),
            self.links_up(),
            pipe.swallowed(),
            PROGRAM_NS.load(Ordering::SeqCst)
        );
        std::thread::sleep(EXPIRY_TAIL);
    }

    /// The pipe carries and answers dials again, and the program's time moves on to the dialler's
    /// redial, until a put and a get cross the new link: what a round of `link-redial` counts.
    unsafe fn redial(&self) {
        let pipe = &self.pair.pipe;
        pipe.mute(false);
        pipe.refuse_dials(false);
        self.advance_by(REDIAL_PASSED_NS);
        self.pair.converge();
    }

    /// Put to the slot the dialler's table gives the listener's node, and wait for the listener to
    /// hear it: a link whose node the table was not read for takes no put to that slot.
    #[cfg(all(
        feature = "peer-slots",
        feature = "config-policy",
        feature = "lease-expiry-close",
        feature = "time-base",
        feature = "link-facts"
    ))]
    unsafe fn put_to_the_listeners_slot(&self) {
        let counts = &self.pair.counts;
        let heard = counts.heard.load(Ordering::SeqCst);
        let ke = view(DATA_KEY);
        let mut bytes = payload();
        let ext = wz_capi_pico::publication::zext_put_options_t {
            links: wz_capi_pico::link_sets::zext_link_set_t {
                slots: 1 << LISTENERS_SLOT,
            },
            ..Default::default()
        };
        assert_eq!(
            wz_capi_pico::publication::zext_put(
                z_session_loan(self.pair.dialler()),
                z_view_keyexpr_loan(&ke),
                z_bytes_move(&mut bytes),
                &delivered_put_options(),
                &ext,
            ),
            Z_OK,
            "a put to the listener's slot is taken"
        );
        assert!(
            wait_for(WAIT_BOUND, || counts.heard.load(Ordering::SeqCst) > heard),
            "a put to the listener's slot did not cross within {WAIT_BOUND:?}"
        );
    }

    /// The links up: those the dialler dialled, and those the listener accepted.
    unsafe fn links_up(&self) -> (usize, usize) {
        use wz_capi_pico::link_facts::{zext_session_get_links, zext_session_links_t};
        let read = |session: &wz_capi_pico::z_owned_session_t| {
            let mut links = zext_session_links_t {
                struct_size: std::mem::size_of::<zext_session_links_t>(),
                ..Default::default()
            };
            assert_eq!(
                zext_session_get_links(z_session_loan(session), &mut links),
                Z_OK,
                "a session's links are read"
            );
            links
        };
        (
            read(self.pair.dialler()).dialled,
            read(self.pair.listener()).accepted,
        )
    }
}

/// The listening session's id, as its config states it. Synthetic.
#[cfg(all(
    feature = "peer-slots",
    feature = "config-policy",
    feature = "lease-expiry-close",
    feature = "time-base",
    feature = "link-facts"
))]
const LISTENERS_ID: &CStr = c"11111111-1111-1111-1111-111111111111";

/// The slot the dialler's table gives the listener's node, past the slots of the pair's own links.
#[cfg(all(
    feature = "peer-slots",
    feature = "config-policy",
    feature = "lease-expiry-close",
    feature = "time-base",
    feature = "link-facts"
))]
const LISTENERS_SLOT: u8 = 9;

/// The table of peers, which names the node of `LISTENERS_ID`. A config borrows its rows for as
/// long as a session opened from it stands.
#[cfg(all(
    feature = "peer-slots",
    feature = "config-policy",
    feature = "lease-expiry-close",
    feature = "time-base",
    feature = "link-facts"
))]
static PEER_SLOTS: [wz_capi_pico::peer_slots::zext_peer_slot_row_t; 1] =
    [wz_capi_pico::peer_slots::zext_peer_slot_row_t {
        zid: [0x11; 16],
        zid_len: 16,
        slot: LISTENERS_SLOT,
        reserved: [0; 6],
    }];

/// What the sessions of `Stage::PeerSlots` are opened with: the pair's time base, the listener an
/// id of its own, and the dialler the table that names it.
#[cfg(all(
    feature = "peer-slots",
    feature = "config-policy",
    feature = "lease-expiry-close",
    feature = "time-base",
    feature = "link-facts"
))]
unsafe fn with_the_listeners_slot(config: &mut wz_capi_pico::z_owned_config_t) {
    on_the_pairs_time_base(config);
    let listens = !wz_capi_pico::zp_config_get(
        wz_capi_pico::z_config_loan(config),
        wz_capi_pico::Z_CONFIG_LISTEN_KEY,
    )
    .is_null();
    if listens {
        assert_eq!(
            wz_capi_pico::zp_config_insert(
                wz_capi_pico::z_config_loan_mut(config),
                wz_capi_pico::Z_CONFIG_SESSION_ZID_KEY,
                LISTENERS_ID.as_ptr()
            ),
            Z_OK,
            "the listener states its id"
        );
        return;
    }
    state_policy(config, c"entity-link-restriction", c"on");
    assert_eq!(
        wz_capi_pico::peer_slots::zext_config_set_peer_slots(
            wz_capi_pico::z_config_loan_mut(config),
            PEER_SLOTS.as_ptr(),
            PEER_SLOTS.len()
        ),
        Z_OK,
        "the dialler's config holds the table of peers"
    );
}

/// The lease expiry stage's pair, an advanced publisher of the dialler and an advanced subscriber
/// of the listener, each gating a link that comes up after its declaration on the history of the
/// node at the far end, and what the subscriber heard.
#[cfg(all(
    feature = "link-history-gate",
    feature = "lease-expiry-close",
    feature = "time-base",
    feature = "link-facts"
))]
struct LinkHistory {
    pair: TimeBasePair,
    advanced: Advanced,
    heard: std::sync::Arc<pipe_pair::Counts>,
}

#[cfg(all(
    feature = "link-history-gate",
    feature = "lease-expiry-close",
    feature = "time-base",
    feature = "link-facts"
))]
impl LinkHistory {
    /// The milliseconds a link waits at most for its node's history, past every round: the
    /// program's time, which a round moves by its redial alone.
    const WAIT_MS: u32 = 60_000;

    #[cfg(feature = "link-tcp")]
    unsafe fn open() -> Self {
        use wz_capi_pico::advanced::{
            ze_advanced_publisher_options_default, ze_advanced_publisher_options_t,
            ze_advanced_subscriber_options_default, ze_advanced_subscriber_options_t,
        };
        use wz_capi_pico::history_storage::{
            zext_advanced_publisher_options_t, zext_advanced_subscriber_options_t,
            zext_declare_advanced_publisher, zext_declare_advanced_subscriber,
        };
        let pair = TimeBasePair::open();
        let heard = std::sync::Arc::new(pipe_pair::Counts::default());
        let ke = view(ADVANCED_KEY);
        let mut options: ze_advanced_publisher_options_t = std::mem::zeroed();
        ze_advanced_publisher_options_default(&mut options);
        options.publisher_options.congestion_control = CONGESTION_BLOCK;
        options.cache.is_enabled = true;
        options.cache.max_samples = 4;
        let ext = zext_advanced_publisher_options_t {
            link_history_ms: Self::WAIT_MS,
            ..zext_advanced_publisher_options_t::DEFAULT
        };
        let mut publisher = std::mem::zeroed();
        assert_eq!(
            zext_declare_advanced_publisher(
                z_session_loan(pair.pair.dialler()),
                &mut publisher,
                z_view_keyexpr_loan(&ke),
                &options,
                &ext,
            ),
            Z_OK,
            "the gated advanced publisher is declared"
        );
        let mut options: ze_advanced_subscriber_options_t = std::mem::zeroed();
        ze_advanced_subscriber_options_default(&mut options);
        options.history.is_enabled = true;
        let ext = zext_advanced_subscriber_options_t {
            link_history: 1,
            ..zext_advanced_subscriber_options_t::DEFAULT
        };
        let mut closure = pipe_pair::sample_closure(&heard);
        let mut subscriber = std::mem::zeroed();
        assert_eq!(
            zext_declare_advanced_subscriber(
                z_session_loan(pair.pair.listener()),
                &mut subscriber,
                z_view_keyexpr_loan(&ke),
                wz_capi_pico::z_closure_sample_move(&mut closure),
                &mut options,
                &ext,
            ),
            Z_OK,
            "the gated advanced subscriber is declared"
        );
        let advanced = Advanced {
            publisher,
            subscriber,
        };
        advanced.converge(&heard);
        Self {
            pair,
            advanced,
            heard,
        }
    }

    /// The link expires, which is not counted, and is dialled again: the new link's history is
    /// asked and answered, and the advanced publisher's puts cross it.
    unsafe fn round(&self) {
        uncounted(|| self.pair.expire());
        self.pair.redial();
        self.advanced.converge(&self.heard);
    }

    unsafe fn close(self) -> (bool, bool) {
        self.advanced.drop_both();
        self.pair.close()
    }
}

/// Run `f` with the window's count paused and no site recorded: what a round does to stand its
/// pair up again for the next round, which is no part of the operation the round measures.
#[cfg(all(
    feature = "lease-expiry-close",
    feature = "time-base",
    feature = "link-facts"
))]
fn uncounted(f: impl FnOnce()) {
    let round = SITE_ROUND.swap(NO_ROUND, Ordering::SeqCst);
    let open = pipe_pair::pause_window();
    f();
    pipe_pair::resume_window(open);
    SITE_ROUND.store(round, Ordering::SeqCst);
}

// ---------------------------------------------------------------------------------------------
// The pairs whose configs state what their sessions are opened with.

/// The key of the dialling session's subscriber whose row of the key set pair's closed set names
/// the set of the dialled link. Synthetic.
#[cfg(all(
    feature = "config-policy",
    feature = "entity-link-table",
    feature = "key-set-closed"
))]
const TABLE_KEY: &CStr = c"noheap/table/sub";

/// The dialling session's link to the listener: the first it dials, its slot 0.
#[cfg(all(
    feature = "config-policy",
    any(
        feature = "switch-doors",
        feature = "keyexpr-on-links",
        feature = "entity-link-table"
    )
))]
const DIALLED_LINK: u64 = 1;

/// The sets of links of the key set pair's sessions: set 1, the dialled link, which the row of the
/// subscriber on `TABLE_KEY` names. Static, since a config borrows its sets for as long as a
/// session opened from it stands.
#[cfg(all(
    feature = "config-policy",
    feature = "entity-link-table",
    feature = "key-set-closed"
))]
static LINK_SETS: [wz_capi_pico::link_sets::zext_link_set_t; 1] =
    [wz_capi_pico::link_sets::zext_link_set_t {
        slots: DIALLED_LINK,
    }];

/// State `policy` `value` on a config.
#[cfg(all(
    feature = "config-policy",
    any(
        feature = "switch-doors",
        feature = "publish-retry",
        feature = "publication-options",
        feature = "get-to-peer",
        feature = "keyexpr-on-links",
        feature = "entity-link-table",
        feature = "key-set-closed",
        feature = "accept-cookie",
        feature = "advanced-node-clock",
        feature = "advanced-source-retention",
        feature = "advanced-time-grammar",
        feature = "concurrent-reads",
        feature = "dial-address-reader",
        feature = "ext-body-rules",
        feature = "handshake-regions",
        feature = "interest-answer",
        feature = "interest-future",
        feature = "link-admission",
        feature = "multicast-send-hold",
        feature = "query-replies-with-final",
        feature = "reassembly-router",
        feature = "scout-group-socket",
        feature = "scout-rx-verdicts",
        feature = "scouting-ext-read-past",
        feature = "tx-fragment-credit",
        feature = "tx-held-wait",
        feature = "accept-pending-close",
        feature = "listen-in-background",
        all(feature = "locality-options-sub", feature = "locality-options-query")
    )
))]
unsafe fn state_policy(config: &mut wz_capi_pico::z_owned_config_t, policy: &CStr, value: &CStr) {
    assert_eq!(
        wz_capi_pico::config_policy::zext_config_set_policy(
            wz_capi_pico::z_config_loan_mut(config),
            policy.as_ptr(),
            value.as_ptr()
        ),
        Z_OK,
        "the test build's domain of {policy:?} holds {value:?}"
    );
}

/// Turn on, for a session of the stated pair, the policies under which its doors take what they
/// state: a set of links, a retry, a destination of a publication and of a get, and hand it the
/// link table.
#[cfg(all(
    feature = "config-policy",
    any(
        feature = "switch-doors",
        feature = "publish-retry",
        feature = "publication-options",
        feature = "get-to-peer",
        feature = "keyexpr-on-links",
        feature = "entity-link-table"
    )
))]
unsafe fn state_statements(config: &mut wz_capi_pico::z_owned_config_t) {
    #[cfg(any(
        feature = "switch-doors",
        feature = "keyexpr-on-links",
        feature = "entity-link-table"
    ))]
    state_policy(config, c"entity-link-restriction", c"on");
    #[cfg(feature = "publish-retry")]
    state_policy(config, c"publisher-admission-retry", c"on");
    #[cfg(feature = "publication-options")]
    state_policy(config, c"targeted-publication", c"on");
    #[cfg(feature = "get-to-peer")]
    state_policy(config, c"targeted-query", c"on");
}

/// Two sessions over the program's pipe whose policies take what the wz doors of a put, a get and
/// a declaration state beside their upstream twins', and the listening session's id, which a
/// publication or a get is addressed to.
#[cfg(all(
    feature = "config-policy",
    any(
        feature = "switch-doors",
        feature = "publish-retry",
        feature = "publication-options",
        feature = "get-to-peer",
        feature = "keyexpr-on-links",
        feature = "entity-link-table"
    )
))]
struct Stated {
    pair: Pair,
    #[cfg(any(feature = "publication-options", feature = "get-to-peer"))]
    listener_id: wz_capi_pico::zid::z_id_t,
}

#[cfg(all(
    feature = "config-policy",
    any(
        feature = "switch-doors",
        feature = "publish-retry",
        feature = "publication-options",
        feature = "get-to-peer",
        feature = "keyexpr-on-links",
        feature = "entity-link-table"
    )
))]
impl Stated {
    #[cfg(feature = "link-tcp")]
    unsafe fn open() -> Self {
        let pair = Pair::open_shaped(true, state_statements);
        #[cfg(any(feature = "publication-options", feature = "get-to-peer"))]
        let listener_id = wz_capi_pico::zid::z_info_zid(z_session_loan(pair.listener()));
        Self {
            pair,
            #[cfg(any(feature = "publication-options", feature = "get-to-peer"))]
            listener_id,
        }
    }

    /// Run one round of `round`, a round of the stated pair's stage.
    unsafe fn run(&self, round: Round) {
        match round {
            Round::SwitchDoors => {
                #[cfg(feature = "switch-doors")]
                self.put_stated(wz_capi_pico::publication::zext_put_options_t {
                    links: wz_capi_pico::link_sets::zext_link_set_t {
                        slots: DIALLED_LINK,
                    },
                    ..Default::default()
                });
            }
            Round::PublishRetry => {
                #[cfg(feature = "publish-retry")]
                self.put_stated(wz_capi_pico::publication::zext_put_options_t {
                    retry: wz_capi_pico::publication::zext_retry_t {
                        attempts: 1,
                        delay_us: 1_000,
                    },
                    ..Default::default()
                });
            }
            Round::PublicationOptions => {
                #[cfg(feature = "publication-options")]
                self.put_addressed();
            }
            Round::PublicationTargets => {
                #[cfg(feature = "publication-targets")]
                self.put_to_nodes();
            }
            Round::PublicationReachedTargets => {
                #[cfg(feature = "publication-reached-targets")]
                self.put_to_list();
            }
            Round::GetToPeer => {
                #[cfg(all(feature = "get-to-peer", feature = "query"))]
                self.get_addressed();
            }
            Round::KeyexprOnLinks => {
                #[cfg(feature = "keyexpr-on-links")]
                self.keyexpr_on_links();
            }
            other => unreachable!("{other:?} runs on its own stage's pair"),
        }
    }

    /// Put through the wz door with `ext` stated, and wait for the listener to hear it.
    #[cfg(any(
        feature = "switch-doors",
        feature = "publish-retry",
        feature = "publication-options"
    ))]
    unsafe fn put_stated(&self, ext: wz_capi_pico::publication::zext_put_options_t) {
        let counts = &self.pair.counts;
        let heard = counts.heard.load(Ordering::SeqCst);
        let ke = view(DATA_KEY);
        let mut bytes = payload();
        assert_eq!(
            wz_capi_pico::publication::zext_put(
                z_session_loan(self.pair.dialler()),
                z_view_keyexpr_loan(&ke),
                z_bytes_move(&mut bytes),
                &delivered_put_options(),
                &ext,
            ),
            Z_OK,
            "a put with its statements is taken"
        );
        assert!(
            wait_for(WAIT_BOUND, || counts.heard.load(Ordering::SeqCst) > heard),
            "a put with its statements did not cross within {WAIT_BOUND:?}"
        );
    }

    /// Put with a priority of its own, addressed to the listening session and reported, and wait
    /// for the listener to hear it.
    #[cfg(feature = "publication-options")]
    unsafe fn put_addressed(&self) {
        use wz_capi_pico::publication::{
            zext_put_options_t, zext_qos_t, zext_send_report_t, ZEXT_QOS_PRIORITY, ZEXT_SEND_SENT,
        };
        let mut report = zext_send_report_t {
            struct_size: std::mem::size_of::<zext_send_report_t>(),
            outcome: u8::MAX,
            reserved: [0; 7],
        };
        self.put_stated(zext_put_options_t {
            qos: zext_qos_t {
                stated: ZEXT_QOS_PRIORITY,
                priority: 4,
                ..Default::default()
            },
            destination: &self.listener_id,
            report: &mut report,
            ..Default::default()
        });
        assert_eq!(report.outcome, ZEXT_SEND_SENT, "the put is reported sent");
    }

    /// Put to a set of nodes, the listening session the one it names, and wait for it to hear the
    /// put: the link is promised room for the put before any of it is sent.
    #[cfg(feature = "publication-targets")]
    unsafe fn put_to_nodes(&self) {
        self.put_stated(wz_capi_pico::publication::zext_put_options_t {
            targets: &self.listener_id,
            target_count: 1,
            ..Default::default()
        });
    }

    /// Put to a list of nodes, the listening session and one no link reaches, its sends reported
    /// link by link, and wait for the listener to hear the put.
    #[cfg(feature = "publication-reached-targets")]
    unsafe fn put_to_list(&self) {
        use wz_capi_pico::link_report::{zext_link_outcome_t, zext_link_report_t};
        use wz_capi_pico::publication::{zext_put_options_t, ZEXT_SEND_SENT, ZEXT_TARGETS_REACHED};
        let nobody = wz_capi_pico::zid::z_id_t { id: [0xee; 16] };
        let list = [self.listener_id, nobody];
        let mut entries: [zext_link_outcome_t; 1] = std::mem::zeroed();
        let mut links = zext_link_report_t {
            struct_size: std::mem::size_of::<zext_link_report_t>(),
            reserved_size: [0; 8 - std::mem::size_of::<usize>()],
            entries: entries.as_mut_ptr(),
            capacity: entries.len(),
            count: 0,
            past_capacity: 0,
            group_entries: 0,
            reserved_group_entries: [0; 7],
        };
        self.put_stated(zext_put_options_t {
            targets: list.as_ptr(),
            target_count: list.len(),
            targets_mode: ZEXT_TARGETS_REACHED,
            link_report: &mut links,
            ..Default::default()
        });
        assert_eq!(
            (links.count, links.past_capacity, entries[0].outcome),
            (1, 0, ZEXT_SEND_SENT),
            "the one node reached is reported sent"
        );
    }

    /// Ask the listener's queryable through a get addressed to the listening session, and wait
    /// for the answer and the get's end.
    #[cfg(all(feature = "get-to-peer", feature = "query"))]
    unsafe fn get_addressed(&self) {
        use wz_capi_pico::get_end::{zext_get, zext_get_options_t};
        let counts = &self.pair.counts;
        let replies = counts.replies.load(Ordering::SeqCst);
        let over = counts.gets_over.load(Ordering::SeqCst);
        let ke = view(pipe_pair::ASK_KEY);
        let mut closure = reply_closure(counts);
        let mut options: wz_capi_pico::z_get_options_t = std::mem::zeroed();
        wz_capi_pico::z_get_options_default(&mut options);
        options.timeout_ms = ANSWERED_GET_TIMEOUT_MS;
        let ext = zext_get_options_t {
            destination: &self.listener_id,
            ..Default::default()
        };
        assert_eq!(
            zext_get(
                z_session_loan(self.pair.dialler()),
                z_view_keyexpr_loan(&ke),
                std::ptr::null(),
                wz_capi_pico::z_closure_reply_move(&mut closure),
                &mut options,
                &ext,
            ),
            Z_OK,
            "a get addressed to the listener is taken"
        );
        assert!(
            wait_for(WAIT_BOUND, || counts.gets_over.load(Ordering::SeqCst)
                > over),
            "a get addressed to the listener did not end within {WAIT_BOUND:?}"
        );
        assert!(
            counts.replies.load(Ordering::SeqCst) > replies,
            "the listener a get is addressed to answers it"
        );
    }

    /// Declare a key expression on the dialled link, read the set it was declared on, and
    /// undeclare it.
    #[cfg(feature = "keyexpr-on-links")]
    unsafe fn keyexpr_on_links(&self) {
        use wz_capi_pico::link_reads::{zext_entity_links_t, zext_keyexpr_get_link_set};
        use wz_capi_pico::link_sets::{zext_declare_keyexpr, zext_keyexpr_options_t};
        let session = z_session_loan(self.pair.dialler());
        let ke = view(DECLARED);
        let ext = zext_keyexpr_options_t {
            links: wz_capi_pico::link_sets::zext_link_set_t {
                slots: DIALLED_LINK,
            },
            ..Default::default()
        };
        let mut declared: z_owned_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            zext_declare_keyexpr(session, &mut declared, z_view_keyexpr_loan(&ke), &ext),
            Z_OK,
            "a key expression is declared on a link"
        );
        let mut links: zext_entity_links_t = std::mem::zeroed();
        links.struct_size = std::mem::size_of::<zext_entity_links_t>();
        assert_eq!(
            zext_keyexpr_get_link_set(wz_capi_pico::z_keyexpr_loan(&declared), &mut links),
            Z_OK
        );
        assert_eq!(
            links.links.slots, DIALLED_LINK,
            "the set it was declared on"
        );
        assert_eq!(
            z_undeclare_keyexpr(session, z_keyexpr_move(&mut declared)),
            Z_OK,
            "a key expression declared on a link is undeclared"
        );
    }
}

/// The keys of the closed set the key set pair's sessions are handed, sorted by bytes:
/// `ASK_KEY`, `DATA_KEY` then `TABLE_KEY`, each ending where `KEY_SET_ENDS` says.
#[cfg(all(feature = "config-policy", feature = "key-set-closed"))]
static KEY_SET_TEXT: &[u8] = b"faults/askfaults/datanoheap/table/sub";
#[cfg(all(feature = "config-policy", feature = "key-set-closed"))]
static KEY_SET_ENDS: [u16; 3] = [10, 21, 37];
/// The set of links the row of the subscriber on `TABLE_KEY` names: set 1 of `LINK_SETS`, and
/// none in a build without the table, which refuses a row that names one.
#[cfg(all(feature = "config-policy", feature = "key-set-closed"))]
const TABLE_SET: u8 = if cfg!(feature = "entity-link-table") {
    1
} else {
    0
};
/// The set's entities, by kind and then key: the listener's subscriber on `DATA_KEY`, the
/// dialler's on `TABLE_KEY` and the listener's queryable on `ASK_KEY`.
#[cfg(all(feature = "config-policy", feature = "key-set-closed"))]
static KEY_SET_ENTITIES: [wz_capi_pico::key_set::zext_key_set_entity_t; 3] = [
    wz_capi_pico::key_set::zext_key_set_entity_t {
        kind: wz_capi_pico::entity_kind::ZEXT_ENTITY_SUBSCRIBER,
        link_set: 0,
        key: 1,
    },
    wz_capi_pico::key_set::zext_key_set_entity_t {
        kind: wz_capi_pico::entity_kind::ZEXT_ENTITY_SUBSCRIBER,
        link_set: TABLE_SET,
        key: 2,
    },
    wz_capi_pico::key_set::zext_key_set_entity_t {
        kind: wz_capi_pico::entity_kind::ZEXT_ENTITY_QUERYABLE,
        link_set: 0,
        key: 0,
    },
];
/// Where each cell's entities start in `KEY_SET_MEMBERS`, a cell a key's and a kind's in the
/// order publisher, subscriber, queryable, querier, token: the queryable of the first key and the
/// subscriber of each of the other two.
#[cfg(all(feature = "config-policy", feature = "key-set-closed"))]
static KEY_SET_OFFSETS: [u16; 16] = [0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 2, 3, 3, 3, 3];
#[cfg(all(feature = "config-policy", feature = "key-set-closed"))]
static KEY_SET_MEMBERS: [u16; 3] = [2, 0, 1];

/// Close a config's key set and hand it the set of the pair's two keys.
#[cfg(all(feature = "config-policy", feature = "key-set-closed"))]
unsafe fn state_key_set(config: &mut wz_capi_pico::z_owned_config_t) {
    use wz_capi_pico::key_set::{zext_config_set_key_set, zext_key_set_t};
    state_policy(config, c"key-set", c"closed");
    let set = zext_key_set_t {
        struct_size: std::mem::size_of::<zext_key_set_t>(),
        text: KEY_SET_TEXT.as_ptr().cast(),
        text_len: KEY_SET_TEXT.len(),
        ends: KEY_SET_ENDS.as_ptr(),
        key_count: KEY_SET_ENDS.len(),
        offsets: KEY_SET_OFFSETS.as_ptr(),
        offset_count: KEY_SET_OFFSETS.len(),
        members: KEY_SET_MEMBERS.as_ptr(),
        member_count: KEY_SET_MEMBERS.len(),
        entities: KEY_SET_ENTITIES.as_ptr(),
        entity_count: KEY_SET_ENTITIES.len(),
    };
    assert_eq!(
        zext_config_set_key_set(wz_capi_pico::z_config_loan_mut(config), &set),
        Z_OK,
        "the config holds the key set"
    );
    #[cfg(feature = "entity-link-table")]
    {
        state_policy(config, c"entity-link-restriction", c"on");
        assert_eq!(
            wz_capi_pico::link_table::zext_config_set_link_sets(
                wz_capi_pico::z_config_loan_mut(config),
                LINK_SETS.as_ptr(),
                LINK_SETS.len()
            ),
            Z_OK,
            "the config holds the sets the key set names"
        );
    }
}

/// Declare a subscriber stating no set on the key whose row of the key set names a set, on the
/// pair's dialler, and undeclare it.
#[cfg(all(
    feature = "config-policy",
    feature = "entity-link-table",
    feature = "key-set-closed"
))]
unsafe fn declared_by_the_table(pair: &Pair) {
    let mut closure = pipe_pair::sample_closure(&pair.counts);
    let mut subscriber: wz_capi_pico::z_owned_subscriber_t = std::mem::zeroed();
    assert_eq!(
        pipe_pair::declare_subscriber(pair.dialler(), TABLE_KEY, &mut closure, &mut subscriber),
        Z_OK,
        "a subscriber whose row names a set is declared"
    );
    assert_eq!(
        wz_capi_pico::z_undeclare_subscriber(wz_capi_pico::z_subscriber_move(&mut subscriber)),
        Z_OK
    );
}

/// The first sequence number the link settings pair's links announce: short of the end of a
/// 16-bit ring, so its rounds' frames number across the ring's end.
#[cfg(feature = "link-settings")]
const NEAR_THE_RING_END: u64 = 0x3FFF - 8;

/// State 16-bit sequence numbers starting near the end of their ring for the pipe's link.
#[cfg(feature = "link-settings")]
#[cfg(feature = "link-tcp")]
unsafe fn state_link_settings(config: &mut wz_capi_pico::z_owned_config_t) {
    use wz_capi_pico::link_settings::{
        zext_config_set_link_settings, zext_link_settings_default, zext_link_settings_t,
        ZEXT_SN_RESOLUTION_BITS_16,
    };
    let mut settings: zext_link_settings_t = std::mem::zeroed();
    settings.struct_size = std::mem::size_of::<zext_link_settings_t>();
    zext_link_settings_default(&mut settings);
    settings.sn_resolution = ZEXT_SN_RESOLUTION_BITS_16;
    settings.initial_sn_stated = 1;
    settings.initial_sn = NEAR_THE_RING_END;
    assert_eq!(
        zext_config_set_link_settings(
            wz_capi_pico::z_config_loan_mut(config),
            pipe_pair::LISTEN.as_ptr(),
            &settings
        ),
        Z_OK,
        "the config holds the link's settings"
    );
}

/// Bound the run of expiries a session holds through, so each message it pushes ends a run.
#[cfg(feature = "tx-expiry-run")]
unsafe fn state_expiry_run(config: &mut wz_capi_pico::z_owned_config_t) {
    assert_eq!(
        wz_capi_pico::zp_config_insert(
            wz_capi_pico::z_config_loan_mut(config),
            wz_capi_pico::config_limits::ZEXT_CONFIG_LIMITS_KEY,
            c"TX_EXPIRY_CLOSE_AFTER=3".as_ptr()
        ),
        Z_OK,
        "the sessions state the run of expiries they hold through"
    );
}

/// Each region a session of the region pair lays its arena in, listener's first; and the next of
/// them a config is handed. Leaked when made, so each outlives the session laid in it.
#[cfg(feature = "object-pool-region")]
static REGIONS: [AtomicUsize; 2] = [AtomicUsize::new(0), AtomicUsize::new(0)];
#[cfg(feature = "object-pool-region")]
static REGION_BYTES: AtomicUsize = AtomicUsize::new(0);
#[cfg(feature = "object-pool-region")]
static NEXT_REGION: AtomicUsize = AtomicUsize::new(0);

/// The alignment every region of the region pair is made on: a page, past any the arena's block
/// asks, so the padding after a region's head is the same in each and an open over a region sized
/// by the probe's asks no more than the probe's did.
#[cfg(feature = "object-pool-region")]
const REGION_ALIGN: usize = 4096;

/// A region of at least `bytes`, zero, on `REGION_ALIGN`, leaked.
#[cfg(feature = "object-pool-region")]
fn leaked_region(bytes: usize) -> *mut u8 {
    let layout = Layout::from_size_align(bytes, REGION_ALIGN).expect("a region's layout");
    // SAFETY: the layout has a size, its region's head at least.
    let region = unsafe { std::alloc::alloc_zeroed(layout) };
    if region.is_null() {
        std::alloc::handle_alloc_error(layout);
    }
    region
}

/// The short region the probe of `region_bytes` hands each open it reads.
#[cfg(feature = "object-pool-region")]
#[cfg(feature = "link-tcp")]
static SHORT_REGION: AtomicUsize = AtomicUsize::new(0);

/// The bytes of the probe's short region: its head and a little arena no session fits in.
#[cfg(feature = "object-pool-region")]
#[cfg(feature = "link-tcp")]
const SHORT_REGION_BYTES: usize =
    wz_capi_pico::session_region::ZEXT_SESSION_REGION_HEAD_BYTES + 1024;

/// Hand a config the probe's short region.
#[cfg(feature = "object-pool-region")]
#[cfg(feature = "link-tcp")]
unsafe fn in_the_short_region(config: &mut wz_capi_pico::z_owned_config_t) {
    use wz_capi_pico::session_region::zext_config_set_session_region;
    assert_eq!(
        zext_config_set_session_region(
            wz_capi_pico::z_config_loan_mut(config),
            SHORT_REGION.load(Ordering::SeqCst) as *mut std::ffi::c_void,
            SHORT_REGION_BYTES
        ),
        Z_OK,
        "the config holds the short region"
    );
}

/// What a session of the region pair asks of its region: the most an open of either side over the
/// pipe asked of a region too short, which refuses it having bound and dialled nothing. Read over
/// the pipe, as the pair opens: an arena over the program's transport holds the queues of each link
/// it may take, so one that listens there asks many times what one over the system's sockets does.
#[cfg(feature = "object-pool-region")]
#[cfg(feature = "link-tcp")]
unsafe fn region_bytes() -> usize {
    use wz_capi_pico::session_region::{
        zext_session_region_get_state, zext_session_region_state_t,
    };
    let short = leaked_region(SHORT_REGION_BYTES);
    SHORT_REGION.store(short as usize, Ordering::SeqCst);
    [pipe_pair::Side::Listening, pipe_pair::Side::Dialling]
        .into_iter()
        .map(|side| {
            assert_eq!(
                pipe_pair::open_answer(side, in_the_short_region),
                wz_capi_pico::result::Z_ERR_SYSTEM_OUT_OF_MEMORY,
                "the {side:?} session's arena asks more than a short region holds"
            );
            let mut state = zext_session_region_state_t {
                struct_size: std::mem::size_of::<zext_session_region_state_t>(),
                ..Default::default()
            };
            assert_eq!(
                zext_session_region_get_state(short.cast(), &mut state),
                Z_OK
            );
            state.asked_bytes
        })
        .max()
        .expect("two sides")
}

/// Hand a config of the region pair the next of the regions.
#[cfg(feature = "object-pool-region")]
unsafe fn in_the_next_region(config: &mut wz_capi_pico::z_owned_config_t) {
    use wz_capi_pico::session_region::zext_config_set_session_region;
    let next = NEXT_REGION.fetch_add(1, Ordering::SeqCst) % REGIONS.len();
    let base = REGIONS[next].load(Ordering::SeqCst) as *mut std::ffi::c_void;
    assert_eq!(
        zext_config_set_session_region(
            wz_capi_pico::z_config_loan_mut(config),
            base,
            REGION_BYTES.load(Ordering::SeqCst)
        ),
        Z_OK,
        "the config holds its region"
    );
}

/// Two sessions over the pipe, each laying its arena in a region of the program's.
#[cfg(feature = "object-pool-region")]
#[cfg(feature = "link-tcp")]
unsafe fn open_in_regions() -> Pair {
    let bytes = region_bytes();
    REGION_BYTES.store(bytes, Ordering::SeqCst);
    for region in &REGIONS {
        region.store(leaked_region(bytes) as usize, Ordering::SeqCst);
    }
    NEXT_REGION.store(0, Ordering::SeqCst);
    Pair::open_shaped(true, in_the_next_region)
}

/// One round of the region pair: the listener's region read, and a put heard.
#[cfg(feature = "object-pool-region")]
unsafe fn region_round(pair: &Pair) {
    use wz_capi_pico::session_region::{
        zext_session_region_get_state, zext_session_region_state_t,
    };
    let mut state = zext_session_region_state_t {
        struct_size: std::mem::size_of::<zext_session_region_state_t>(),
        ..Default::default()
    };
    let base = REGIONS[0].load(Ordering::SeqCst) as *const std::ffi::c_void;
    assert_eq!(zext_session_region_get_state(base, &mut state), Z_OK);
    assert!(
        state.held_bytes > 0,
        "the listener's arena lies in its region"
    );
    pair_put_and_hear(pair);
}

/// The pipe pair with the listening session's read task stopped, so the program steps it.
#[cfg(all(feature = "session-step", feature = "multi-thread"))]
unsafe fn open_stepped() -> Pair {
    let mut pair = Pair::open(true);
    assert_eq!(
        wz_capi_pico::zp_stop_read_task(wz_capi_pico::z_session_loan_mut(&mut pair.listener)),
        Z_OK,
        "the listening session's read task stops"
    );
    pair
}

/// Put from the dialler, and step the listening session until it hears it.
#[cfg(all(feature = "session-step", feature = "multi-thread"))]
unsafe fn put_and_step(pair: &Pair) {
    let counts = &pair.counts;
    let heard = counts.heard.load(Ordering::SeqCst);
    let mut bytes = payload();
    assert_eq!(
        put_delivered(pair.dialler(), &mut bytes),
        Z_OK,
        "a put is taken"
    );
    step_until(pair.listener(), || {
        counts.heard.load(Ordering::SeqCst) > heard
    });
}

/// Step `session` until `done`, at most `WAIT_BOUND`.
#[cfg(all(feature = "session-step", feature = "multi-thread"))]
unsafe fn step_until(session: &wz_capi_pico::z_owned_session_t, done: impl Fn() -> bool) {
    use wz_capi_pico::session_step::{zext_session_step, zext_session_step_report_t};
    let deadline = std::time::Instant::now() + WAIT_BOUND;
    while !done() {
        assert!(
            std::time::Instant::now() < deadline,
            "a step did not bring it within {WAIT_BOUND:?}"
        );
        let mut report = zext_session_step_report_t::default();
        assert_eq!(
            zext_session_step(z_session_loan(session), 1, &mut report),
            Z_OK,
            "a step is taken"
        );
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
    open_window(None);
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
    let place = Round::ALL
        .iter()
        .position(|of| *of == round)
        .unwrap_or(NO_ROUND);
    let before = LIVE_ALLOCATIONS.load(Ordering::SeqCst);
    HELD_ON.store(SITES_ON.load(Ordering::SeqCst), Ordering::SeqCst);
    for index in 0..WINDOWS {
        seen.push(window(open, round, index));
    }
    let after = LIVE_ALLOCATIONS.load(Ordering::SeqCst);
    if SITES_ON.load(Ordering::SeqCst) {
        end_held(place);
    }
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
    let only = std::env::var(STAGE_VARIABLE).ok();
    let opens: Option<u32> = std::env::var(OPENS_VARIABLE)
        .ok()
        .map(|opens| opens.parse().expect("the number of opens is a count"));
    let repeat: u32 = std::env::var(REPEAT_VARIABLE).ok().map_or(1, |repeat| {
        repeat.parse().expect("the number of runs is a count")
    });
    let (seen, balanced, dropped) = unsafe {
        let mut seen: Vec<(Round, Vec<Seen>, u64)> = Vec::new();
        let (mut balanced, mut dropped) = (true, true);
        for stage in Stage::ALL {
            if only
                .as_deref()
                .is_some_and(|name| name != format!("{stage:?}"))
            {
                continue;
            }
            let rounds: Vec<Round> = Round::ALL
                .into_iter()
                .filter(|round| round.built() && round.stage() == stage)
                .collect();
            if rounds.is_empty() {
                continue;
            }
            if let Some(opens) = opens {
                for open in 0..opens {
                    eprintln!("c1nh: {stage:?} open {open} of {opens}");
                    let Some(stage_open) = stage.open() else {
                        break;
                    };
                    let (closures, transports) = stage_open.close();
                    balanced &= closures;
                    dropped &= transports;
                }
                continue;
            }
            for run in 0..repeat {
                // A line before and after each step, so a run that stops names the step it stopped
                // in; none of them carries the reading's prefix.
                eprintln!("c1nh: {stage:?} opening, run {run} of {repeat}");
                let Some(mut open) = stage.open() else {
                    eprintln!("c1nh: {stage:?} not opened");
                    break;
                };
                for round in rounds.iter().copied() {
                    eprintln!("c1nh: {stage:?} {round:?} counting");
                    let (windows, grown) = measure(&mut open, round);
                    eprintln!("c1nh: {stage:?} {round:?} counted");
                    match seen.iter_mut().find(|(of, _, _)| *of == round) {
                        Some((_, all, held)) => {
                            all.extend(windows);
                            *held += grown;
                        }
                        None => seen.push((round, windows, grown)),
                    }
                }
                eprintln!("c1nh: {stage:?} closing");
                let (closures, transports) = open.close();
                eprintln!("c1nh: {stage:?} closed");
                balanced &= closures;
                dropped &= transports;
            }
        }
        (seen, balanced, dropped)
    };
    assert!(balanced, "every closure the library was handed is dropped");
    assert!(dropped, "both transports are let go");
    assert_eq!(PANICS.load(Ordering::SeqCst), 0, "a thread panicked");

    if opens.is_some() || (only.is_some() && !SITES_ON.load(Ordering::SeqCst)) {
        return;
    }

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
        let held = std::mem::take(&mut *HELD_SITES.lock().unwrap_or_else(PoisonError::into_inner));
        let records = held
            .into_iter()
            .map(|(round, stack)| (round, site_of(&stack.to_string())));
        for line in held_lines(records) {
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
                let most = format!("windows={} max_allocs={most} grown={grown}", windows.len());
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

/// A test runs on a thread of its own and starts others, none of them the harness's thread the
/// count leaves out, so what a family makes on them is counted whatever the harness prints beside.
#[test]
fn no_thread_a_test_runs_is_left_out_of_the_count() {
    assert!(
        !pipe_pair::on_the_harness_thread(),
        "the test's own thread is counted"
    );
    assert!(
        !pipe_pair::on_the_harness_thread(),
        "the answer read once stands for the thread"
    );
    let spawned = std::thread::spawn(pipe_pair::on_the_harness_thread)
        .join()
        .expect("the thread ends");
    assert!(!spawned, "a thread the test starts is counted");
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

/// The held lines name each round and site once, with the blocks held there. Turned red by a line a
/// block, or by one site of two rounds told as one.
#[test]
fn blocks_held_at_one_site_are_one_line_a_round() {
    let place = |round: Round| {
        Round::ALL
            .iter()
            .position(|of| *of == round)
            .expect("the round is counted")
    };
    let records = [
        (place(Round::PutSmall), String::from("one")),
        (place(Round::MatchingListener), String::from("one")),
        (place(Round::PutSmall), String::from("one")),
    ];
    let mut lines = held_lines(records);
    lines.sort_unstable();
    assert_eq!(
        lines,
        [
            format!("{SITE_PREFIX} MatchingListener held=1 one"),
            format!("{SITE_PREFIX} PutSmall held=2 one"),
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
#[cfg(feature = "link-tcp")]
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
