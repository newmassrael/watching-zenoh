// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The client node of the Zephyr image on the fixed-memory profile: the node of `run_client` in
//! `lib.rs` with every table it holds in a `static` this file declares. The node itself (its
//! storage, its factory, its documents and the loop that drives it) is
//! `wz_session_mcu::slot_node`, which `deploy/host-slot-node` runs too; this file is the board's
//! half of it: Zephyr's sockets as the stack (`wz_runtime_zephyr::net::ZephyrStack`), the board's
//! clock, entropy, address and identity, and its console and stack watch as the [`ZephyrPort`].
//!
//! | what | where | bound |
//! | --- | --- | --- |
//! | sessions, dialled | `NODE.sessions`, `pumps`, the runtime's task table | [`SESSIONS`] |
//! | the link's receive buffer | `NODE.rx`, claimed by the session's driver | [`RX`] bytes |
//! | the frame being sent | `NODE.tx`, claimed by the session's driver | [`TX`] bytes |
//! | the observer, with the two queryables | `NODE.app` | the registry's own capacity |
//! | the endpoint it dials | [`crate::ENDPOINTS`], a `static` list | the connect manager's rows |
//! | the declarations it sends | [`DECLARED`], a `static` list | [`DOCS`] |
//!
//! # What this build is, and is not
//!
//! The node's own storage is above, and with it the Rust image has NO allocator: it declares none
//! (`zephyr_image_no_heap!`), `wz-runtime-zephyr` is built without its `alloc`, and the session
//! tier is the slot profile's, so no crate of the graph names `alloc`. The no-allocator link gate
//! takes that as its proof: a program that allocates anywhere does not link without a global
//! allocator. What it does NOT cover is the Zephyr kernel's own heap (its network stack and POSIX
//! layer), which the image still configures; `CONFIG_HEAP_MEM_POOL_SIZE` is what the kernel is
//! given for it, and what the kernel takes of it after start-up is measured, not assumed.
//!
//! The CMake build selects this profile with `CONFIG_WZ_FIXED_MEMORY` for the client node
//! (`CONFIG_WZ_ROLE_CLIENT`), the same switch the lwIP admin node has.

#[cfg(feature = "tls")]
use wz::runtime_zephyr::glue::log_args;
use wz::runtime_zephyr::glue::{log, log_parts, stack_usage, yield_us};
use wz::runtime_zephyr::net::await_board_ip;
#[cfg(not(feature = "tls"))]
use wz::runtime_zephyr::net::{board_zid_fixed, ZephyrStack};
use wz::runtime_zephyr::stack::StackWatch;
use wz::runtime_zephyr::{ZephyrClock, ZephyrEntropy};
use wz_runtime_coop::session_drive::{pump_task_cell_bytes, SlotStack};
use wz_runtime_coop::{CoopRuntime, CoopTime};
#[cfg(feature = "tls")]
use wz_session_core::byte_cells::ByteCells;
use wz_session_core::entropy::EntropySource;
use wz_session_core::session_slot::SessionSlots;
use wz_session_core::text_out::LogPart;
use wz_session_mcu::slot_client::Listening;
use wz_session_mcu::slot_dial::EventsOf;
#[cfg(not(feature = "get"))]
use wz_session_mcu::slot_node::Answering;
use wz_session_mcu::slot_node::NoPlane;
use wz_session_mcu::slot_node::SessionLayer;
use wz_session_mcu::slot_node::{
    ClientNode, Declared, Document, Entities, NodeIdentity, NodeLoop, NodePort, NodeStorage,
    SIGNING_KEY_BYTES,
};
#[cfg(feature = "tls")]
use wz_tls_mbedtls::stream::RING_CELL_BYTES;
use LogPart::{Str, U64};

use crate::{
    BATCH_SIZE, CONFIG_BODY, CONFIG_KEY, ENDPOINTS, IDLE_SLEEP_US, NODE_ID, STACK_CHECK_MS,
    STATUS_BODY, STATUS_KEY, TICK_HZ,
};

/// Sessions the node holds at most: the one it dials.
const SESSIONS: usize = 1;
/// The two rings of the secure channel's stream, a cell for each session: a table of their own and
/// not the stream, so a dialled link moves into its slot without them.
#[cfg(feature = "tls")]
static RINGS: ByteCells<RING_CELL_BYTES, SESSIONS> = ByteCells::new();
/// The runtime's task table: a pump task per session, and nothing else runs as a task.
const TASKS: usize = SESSIONS;
/// The application layer of the node's sessions: the node that asks nothing keeps no table of
/// requests (`Answering`, with the pending-query limits at 0), and a node that asks (`get`) keeps
/// the session's pending queries in it.
#[cfg(not(feature = "get"))]
type AskLayer = Answering;
#[cfg(feature = "get")]
type AskLayer = crate::fixed_get::Layer;
/// The link driver of the node's stack, which the session's pump is generic over.
type Driver = <Stack as SlotStack>::Driver;
/// Bytes of one task cell: what the task of a session is, as the compiler lays it out for this
/// image's types (the pump's handle and the application layer's state, the layer being most of it,
/// and growing with the rows of the pending table for a node that asks), and not a figure written
/// beside it: a layer that grows grows the cell, and the cell is never one the spawn refuses.
const TASK_BYTES: usize = pump_task_cell_bytes::<
    Clock,
    <Stack as SlotStack>::Pump,
    Driver,
    EventsOf<<AskLayer as SessionLayer<Clock, Driver>>::Events>,
>();
/// Timers the runtime holds: the handshake and lease deadlines of the session.
const TIMERS: usize = 4;
/// Extra bytes a link's receive buffer holds beyond one batch, so a datagram that carries a batch
/// and a transport header is not truncated.
const RX_SLACK: usize = 64;
/// The receive buffer of the session's driver.
const RX: usize = BATCH_SIZE as usize + RX_SLACK;
/// The storage the session's frames are encoded into: the largest frame it sends is one batch, which
/// is the budget the driver states as its link's frame bound.
const TX: usize = BATCH_SIZE as usize;
/// The bytes of the arena the loop's own state is built in (the host, the factory and the node of
/// the session it dials): 552 for the client that only answers, from the sizes of those three on
/// the kit, and the 248 bytes of what the connect manager's planner asked for in the call it runs
/// (`ConnectManager::actions`, a field since it was a local of a frame on the stack of the thread
/// that ticks it); the loop checks the number when it is compiled, and a build that grows past it
/// stops. The numbers are the node's under the limits the image states (`overlays/t2g_client.conf`
/// and `overlays/t2g_client_fixed.conf`: one endpoint to connect, no pending query, no
/// subscription), which `west` hands cargo as `WZ_LIMIT_*`; a build with the crates' own larger
/// defaults is a larger node, and needs more than 2,432 bytes where the image needs 832. The
/// no-allocator gate's census builds this image with these limits for that reason
/// (`FIXED_CLIENT_LIMITS` in `scripts/lib/no_allocator_link_gate.py`). The assertion is evaluated
/// when the node's code is generated, so `cargo check` does not see it and `cargo build` does. A
/// node that asks keeps its pending queries in the layer the factory holds, so it is given more.
/// The client over the secure channel holds the channel in its stack, which the node and the host
/// each carry; it is a verify image with no budget row, and is given room.
#[cfg(not(any(feature = "get", feature = "tls")))]
const RUN: usize = 832;
#[cfg(all(feature = "get", not(feature = "tls")))]
const RUN: usize = 960;
#[cfg(feature = "tls")]
const RUN: usize = 1792;
/// The queryables the node declares: its status and its config.
const DOCS: usize = 2;
/// How long the node waits for the board to have an address: a DHCP lease on a slow link takes
/// seconds, and a board with no link or no server never gets one.
const ADDRESS_WAIT_MS: u32 = 30_000;

/// The most the node's link sleeps when its session has nothing due sooner
/// (`CONFIG_WZ_IDLE_WAIT_MS`, handed to cargo as `WZ_IDLE_WAIT_MS`); 0 keeps the tick. The node
/// holds ONE session and its loop waits on nothing else, which is what lets its link sleep.
const IDLE_WAIT_MS: u32 = match parse_decimal(match option_env!("WZ_IDLE_WAIT_MS") {
    Some(text) => text,
    None => "0",
}) {
    Some(value) => value,
    None => panic!("WZ_IDLE_WAIT_MS is not a decimal number"),
};

/// A decimal number read when the image compiles, so that a value the build was given that is not
/// one (empty, a sign, a letter, past `u32`) stops the build instead of reading as zero.
pub(crate) const fn parse_decimal(text: &str) -> Option<u32> {
    let bytes = text.as_bytes();
    if bytes.is_empty() {
        return None;
    }
    let mut value = 0u32;
    let mut at = 0;
    while at < bytes.len() {
        let digit = bytes[at];
        if !digit.is_ascii_digit() {
            return None;
        }
        value = match value.checked_mul(10) {
            Some(shifted) => match shifted.checked_add((digit - b'0') as u32) {
                Some(next) => next,
                None => return None,
            },
            None => return None,
        };
        at += 1;
    }
    Some(value)
}

/// How often the loop says how many times it went round: the figure that tells a node that
/// sleeps from one that polls.
const LOOP_REPORT_MS: u64 = 5_000;

/// The loop's sleep between two dials, in the unit the node takes. The kernel sleep the image
/// states ([`IDLE_SLEEP_US`]) is a signed microsecond count, and one that is not positive would
/// let the loop spin above the network stack's threads.
const IDLE_SLEEP: u32 = {
    assert!(IDLE_SLEEP_US > 0, "the idle sleep is not positive");
    IDLE_SLEEP_US as u32
};

pub(crate) type Clock = ZephyrClock<TICK_HZ>;
#[cfg(not(feature = "tls"))]
type Stack = ZephyrStack;
#[cfg(feature = "tls")]
type Stack = crate::fixed_tls::Stack;

/// The table of session slots this image places, as the node's storage holds it: one type for the
/// assertion below and the probe.
type Slots = SessionSlots<
    CoopRuntime<Clock, <Stack as SlotStack>::Driver>,
    CoopTime<Clock>,
    <Stack as SlotStack>::Driver,
    ZephyrEntropy,
    SESSIONS,
>;
/// The bytes ONE typed session slot takes in this image, as the compiler lays it out for the
/// target the image is built for.
const SLOT_BYTES: usize = Slots::slot_bytes();

/// The measured size of one typed session slot, as the SIZE of a symbol: see `fixed_node.rs`.
#[cfg(feature = "slot-bytes-probe")]
#[no_mangle]
#[used]
pub static WZ_SESSION_SLOT_BYTES: [u8; SLOT_BYTES] = [0; SLOT_BYTES];

// The tables are held under the numbers the deploy file states for the machine (`session_pool`):
// the sessions fit the generated table, the runtime's tables fit the task and timer ceilings,
// ONE typed session slot, as the compiler lays it out for the target, fits the generated slot
// ceiling, and the registry holds the node's queryables. A deploy file that lowers a number, or
// an image that outgrows one, is a build failure that names the line.
const _: () = {
    use wz_session_core::caps::{MAX_QUERYABLES, MAX_TASKS, MAX_TIMERS};
    use wz_session_core::session_slot_pool_mcu::{SLOT_COUNT, SLOT_SIZE};
    assert!(
        SESSIONS <= SLOT_COUNT,
        "SESSIONS exceeds the generated session table"
    );
    assert!(
        TASKS <= MAX_TASKS,
        "TASKS exceeds the deploy file's max_tasks"
    );
    assert!(
        TIMERS <= MAX_TIMERS,
        "TIMERS exceeds the deploy file's max_timers"
    );
    assert!(
        SLOT_BYTES <= SLOT_SIZE,
        "one typed session slot exceeds the generated slot ceiling"
    );
    assert!(
        DOCS <= MAX_QUERYABLES,
        "DOCS exceeds the registry's queryable limit"
    );
};

/// The node's big tables, in one `static` whose initial value is ALL ZERO BYTES, so the linker
/// places it in `.bss` (RAM) and not in `.data` (RAM and a copy of it in flash): one non-zero byte
/// anywhere in a `static` moves all of it (`wz_session_mcu::slot_node`, shared with the host).
type Storage =
    NodeStorage<Clock, Stack, ZephyrEntropy, TASKS, TASK_BYTES, TIMERS, SESSIONS, RX, TX, RUN>;

// The bytes of the storage block, as an absolute symbol of the image, which takes no byte of flash
// or RAM (as Zephyr's own `CONFIG_*` symbols): on the heap profile the block is taken at start and
// no symbol of the image has its size, and the kit lane's ceiling against zenoh-pico reads the
// block out of the build (`scripts/lib/pico_ceiling_gate.py`, `docs/upstream-parity.md` D8).
core::arch::global_asm!(
    ".globl wz_storage_block_bytes",
    ".set wz_storage_block_bytes, {bytes}",
    bytes = const core::mem::size_of::<Storage>(),
);

/// Where the storage block comes from. On the fixed profile it is a static the image declares. On
/// the heap profile of the client (`CONFIG_WZ_STORAGE_HEAP`, feature `heap-storage`) it is the same
/// block taken once from the kernel heap at start: the session code is the slot profile's in both,
/// the tables are bounded by the same limits, and only where the bytes are differs. The block lives
/// for the node's whole life and is never given back.
#[cfg(not(feature = "heap-storage"))]
static NODE: Storage = Storage::new();

/// The storage block, taken from the kernel heap: `None` when the heap has no room for it.
///
/// The block is the value of `Storage::new()` because that value is ALL ZERO BYTES: it is the
/// invariant that puts the static of the fixed profile in `.bss` and not in `.data` (see the
/// comment on [`Storage`]; a non-zero byte anywhere would put eleven kilobytes in flash, which the
/// text budget would show). The heap hands the block back zeroed. It is not written as a value: the
/// value is 11 KB, more than the stack of the thread that would build it (the first form of this
/// function wrote `Storage::new()` over the block, the compiler built it on the stack first, and
/// the fill of it ran into the main thread's stack guard).
#[cfg(feature = "heap-storage")]
fn node_storage() -> Option<&'static Storage> {
    use core::alloc::Layout;
    let layout = Layout::new::<Storage>();
    // SAFETY: the layout has a non-zero size; the pointer is checked for null before it is used.
    let block = unsafe { alloc::alloc::alloc_zeroed(layout) }.cast::<Storage>();
    if block.is_null() {
        return None;
    }
    // SAFETY: `block` is aligned for a `Storage`, holds as many zero bytes as one, and nothing else
    // reaches it; zero bytes are the value of `Storage::new()` (above), so it is a live `Storage`,
    // and the reference lasts for the program because the block is never freed.
    Some(unsafe { &*block })
}

/// The storage the node places its tables in.
#[cfg(not(feature = "heap-storage"))]
fn node_storage() -> Option<&'static Storage> {
    Some(&NODE)
}

/// The queryables the node declares on each session, in the order of their registrations.
static DECLARED: Declared<DOCS> = Declared::new();

/// What the node answers: its connect status and its config, under its admin keys.
const DOCUMENTS: [Document; DOCS] = [
    Document {
        key: STATUS_KEY,
        body: STATUS_BODY,
    },
    Document {
        key: CONFIG_KEY,
        body: CONFIG_BODY,
    },
];

/// The board's console and sleep, and its stack watch: what the node's loop cannot know.
struct ZephyrPort {
    stack_watch: StackWatch,
    next_stack_check_ms: u64,
    /// The channel's arena peak the last `tls arena` line said (the secure-channel client only).
    #[cfg(feature = "tls")]
    arena_reported: usize,
}

impl NodePort for ZephyrPort {
    const NAME: &'static str = "zephyr-wz-client";

    fn log(&mut self, line: &[LogPart<'_>]) {
        log_parts(line);
    }

    fn idle(&mut self, us: u32) {
        yield_us(i32::try_from(us).unwrap_or(i32::MAX));
    }

    /// The stack's high-water mark, when it rises. The read walks the whole stack, so it is made
    /// every [`STACK_CHECK_MS`] and not on every round; the mark persists, so a peak between two
    /// reads is not lost.
    fn observe(&mut self, now_ms: u64) {
        if now_ms < self.next_stack_check_ms {
            return;
        }
        self.next_stack_check_ms = now_ms + STACK_CHECK_MS;
        if let Some(usage) = self.stack_watch.observe_peak(stack_usage()) {
            log_parts(&[
                Str("stack: peak "),
                U64(u64::from(usage.peak())),
                Str(" of "),
                U64(u64::from(usage.size)),
                Str(" bytes"),
            ]);
        }
        // The channel's arena, read the same way: a line when its peak grows.
        #[cfg(feature = "tls")]
        if let Some((peak, size)) = crate::fixed_tls::arena_peak_growth(&mut self.arena_reported) {
            log_parts(&[
                Str("tls arena: peak "),
                U64(peak as u64),
                Str(" of "),
                U64(size as u64),
                Str(" bytes"),
            ]);
        }
    }
}

/// Assemble the node and run it. Returns only when it cannot start; the value is the reason, as a
/// nonzero code the C `main()` prints. The heap client's `run_client`, over the statics above.
///
/// The set-up is [`start`], out of line: this function is the bottom of the main thread's stack
/// for the node's whole life, so what it holds is under every call the node makes. It holds the
/// console and the node as `start` hands it back, a few words; the identity, the stack, the key
/// and the node's parts (some 700 bytes of this frame while they were built here) are in `start`'s
/// frame, which is gone before the first round.
pub fn run() -> i32 {
    let mut port = ZephyrPort {
        stack_watch: StackWatch::new(),
        next_stack_check_ms: 0,
        #[cfg(feature = "tls")]
        arena_reported: 0,
    };
    // Driven where `start` handed it back: moved out of the `Result`, the node was a second copy in
    // this frame, which is under every call the node makes.
    let mut started = start(&mut port);
    match &mut started {
        Ok(running) => running.drive(&mut port),
        Err(code) => *code,
    }
}

/// Everything [`run`] does before the node's first round: the key, the address, the identity, the
/// stack and the node, set up. `Err` is the exit code of a node that could not start.
#[inline(never)]
fn start(port: &mut ZephyrPort) -> Result<impl NodeLoop<ZephyrPort>, i32> {
    // The cookie-signing key is a secret, so it comes from the board's entropy source and a board
    // that cannot supply it stops the node: a predictable key is worse than no node.
    let mut key = [0u8; SIGNING_KEY_BYTES];
    if ZephyrEntropy.try_fill_bytes(&mut key).is_err() {
        log(c"wz: FAIL - the board's entropy source could not fill the signing key");
        return Err(2);
    }
    let Some(storage) = node_storage() else {
        log(c"wz: FAIL - the kernel heap has no room for the node's storage");
        return Err(3);
    };
    let Some(address) = await_board_ip(ADDRESS_WAIT_MS) else {
        log(c"wz: FAIL - the board's interface never got an address of its family");
        return Err(1);
    };
    // Over the secure channel the node's zid is the one its key names (decision D1), and its
    // certificate is printed for the router's operator to pin; otherwise the board derives it.
    #[cfg(feature = "tls")]
    let channel = match crate::fixed_tls::identity(c"CN=wz-zephyr-client") {
        Ok(channel) => channel,
        Err(why) => {
            log(why);
            return Err(2);
        }
    };
    #[cfg(feature = "tls")]
    let identity = {
        channel.certificate_pem(log_args);
        NodeIdentity::new(&channel.zid(), key)
    };
    #[cfg(not(feature = "tls"))]
    let identity = board_zid_fixed().and_then(|(zid, len)| NodeIdentity::new(&zid[..len], key));
    let Some(identity) = identity else {
        log(c"wz: FAIL - the board gave no identity to derive a zenoh id from");
        return Err(1);
    };

    #[cfg(not(feature = "tls"))]
    let stack = Stack::new(
        address,
        &storage.rx,
        &storage.tx,
        wz_runtime_coop::stream_link::NoDial,
    );
    #[cfg(feature = "tls")]
    let stack = crate::fixed_tls::stack(address, &storage.rx, &storage.tx, &RINGS, channel);
    let stack = if IDLE_WAIT_MS > 0 {
        stack.with_idle_wait_ms(IDLE_WAIT_MS)
    } else {
        stack
    };
    // A node that asks has its getter's layer and application; one that only answers has neither.
    #[cfg(not(feature = "get"))]
    let (layer, app) = (Answering, ());
    #[cfg(feature = "get")]
    let (layer, app) = {
        crate::fixed_get::PLAN.set(&crate::fixed_get::ASK);
        (crate::fixed_get::layer(), crate::fixed_get::app())
    };
    let node = ClientNode {
        storage,
        declared: &DECLARED,
        clock: Clock::default(),
        stack,
        listening: Listening::NONE,
        plane: NoPlane,
        identity,
        batch_size: BATCH_SIZE,
        policy: crate::resolve_policy(),
        limits: crate::resolve_limits(),
        entropy: || ZephyrEntropy,
        endpoints: &ENDPOINTS,
        peers: &[],
        documents: &DOCUMENTS,
        entities: Entities::NONE,
        layer,
        idle_sleep_us: IDLE_SLEEP,
        report_every_ms: LOOP_REPORT_MS,
    };
    // The line a lane (or a person at the console) waits for: who the node claims to be and the
    // router it dials.
    node.start(port, app, |_, zid_hex| {
        log_parts(&[
            Str("ZEPHYR-WZ-CLIENT READY "),
            Str(NODE_ID),
            Str(" "),
            Str(zid_hex),
            Str(" "),
            Str(env!("WZ_CLIENT_ENDPOINT")),
        ]);
    })
}
