// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! zephyr-admin-node (Rust staticlib) — a wz node on a Zephyr board that a zenoh
//! host reconfigures through the node's admin space.
//!
//! The node is `wz_session_mcu::admin_node::AdminNode`: it listens for a
//! session, answers upstream's admin GET under its zid (`@/<zid>/peer/**`), and a
//! PUT on `@/<zid>/peer/config/connect/endpoints` makes it dial the endpoints
//! named. It is the node the QEMU lwIP firmware (deploy/mcu-admin-node) is; what
//! this firmware changes is the stack under it, which the BOARD chooses, so that a
//! lab can drive one on whatever it has on the bench.
//!
//! What a board contributes is a [`NodeNet`]: its links (`OwnedSetLinks`), the
//! address it advertises, the id it claims, and whatever work its stack needs
//! each pass. [`net_zephyr`] is Zephyr's own sockets, for a board whose
//! Ethernet Zephyr drives. Nothing in the node's assembly or its loop names a
//! board, an address, an id, a clock rate or a random source: each is read from
//! the board (devicetree, Kconfig, its interface, its entropy device).
//!
//! The Zephyr C `main()` (src/main.c) calls [`wz_app_main`], which returns only
//! when the node could not start: a running node never does.
#![no_std]

// S9e -- the heap profile's: the growable node, the Zephyr sockets' stack and the console
// lines built on the heap. A build of the fixed-memory profile with the defaults off links
// no `alloc` crate, and declares no allocator (`zephyr_image_no_heap!` below).
#[cfg(any(feature = "heap", feature = "client-node", feature = "heap-storage"))]
extern crate alloc;

// The growable node's imports (S9c: the `fixed-memory` profile runs `fixed_node`'s
// instead, over statics, and the heap node does not exist in it).
#[cfg(not(storage_fixed))]
use alloc::format;
#[cfg(not(storage_fixed))]
use alloc::rc::Rc;
#[cfg(all(role_admin, not(storage_fixed)))]
use alloc::string::String;
#[cfg(not(storage_fixed))]
use alloc::vec::Vec;

#[cfg(not(storage_fixed))]
use wz::runtime_coop::owned_session::OwnedSetLinks;
#[cfg(not(storage_fixed))]
use wz::runtime_coop::session_runtime::SessionEntropy;
#[cfg(any(not(storage_fixed), feature = "mac-cyt4bf"))]
use wz::runtime_coop::ClockSource;
#[cfg(not(storage_fixed))]
use wz::runtime_coop::{CoopLocalSet, CoopRuntime};
use wz::runtime_zephyr::core_clock::{assess_core_clock, CoreClockOutcome};
#[cfg(not(any(all(role_client, storage_fixed), feature = "fixed-admin")))]
use wz::runtime_zephyr::glue::log;
#[cfg(any(feature = "net-lwip-mac", feature = "spi-probe"))]
use wz::runtime_zephyr::glue::log_args;
use wz::runtime_zephyr::glue::{core_clock_hz, log_parts};
#[cfg(not(storage_fixed))]
use wz::runtime_zephyr::glue::{log_line, stack_usage, yield_us};
#[cfg(not(storage_fixed))]
use wz::runtime_zephyr::stack::StackWatch;
#[cfg(any(not(storage_fixed), feature = "mac-cyt4bf"))]
use wz::runtime_zephyr::ZephyrClock;
#[cfg(not(any(all(role_client, storage_fixed), feature = "fixed-admin")))]
use wz::runtime_zephyr::ZephyrEntropy;
#[cfg(not(storage_fixed))]
use wz_session_core::entropy::EntropySource;
use wz_session_core::limits::SessionLimits;
use wz_session_core::policy::SessionPolicy;
#[cfg(all(role_client, not(storage_fixed)))]
use wz_session_core::query_sink::{AnswerParts, BoxedQuerySink};
#[cfg(all(role_client, not(storage_fixed)))]
use wz_session_core::sample::EncodingHint;
#[cfg(not(storage_fixed))]
use wz_session_core::session_init_params::{SessionInitParams, SessionZid};
#[cfg(not(storage_fixed))]
use wz_session_core::session_timeouts::SessionTimeouts;
#[cfg(not(storage_fixed))]
use wz_session_core::signing_key::SigningKey;
#[cfg(not(storage_fixed))]
use wz_session_core::zid_hex::zid_to_zenoh_hex;
#[cfg(not(storage_fixed))]
use wz_session_core::WhatAmI;
#[cfg(all(role_admin, not(storage_fixed)))]
use wz_session_mcu::admin_host::ConnectControl;
#[cfg(all(role_admin, not(storage_fixed)))]
use wz_session_mcu::admin_node::AdminNode;
#[cfg(all(role_admin, not(storage_fixed)))]
use wz_session_mcu::admin_status::{NodeIdentity, NodeStatus};
#[cfg(all(role_client, not(storage_fixed)))]
use wz_session_mcu::client_node::ClientNode;
#[cfg(role_client)]
use wz_session_mcu::connect_manager::StaticEndpoints;

#[cfg(all(role_client, storage_fixed))]
mod fixed_client;
#[cfg(all(feature = "get", role_client, storage_fixed))]
mod fixed_get;
#[cfg(all(
    role_admin,
    storage_fixed,
    feature = "net-lwip-mac",
    not(feature = "fixed-tcp")
))]
mod fixed_node;
// The same node with its links on `tcp/` over lwIP's streams (`CONFIG_WZ_LINK_TCP`): it replaces
// `fixed_node`, which is the datagram node, and a build has one of them.
#[cfg(all(role_admin, storage_fixed, feature = "fixed-tcp"))]
mod fixed_tcp;
// The admin node over Zephyr's sockets, which takes a session only through the secure channel.
#[cfg(feature = "fixed-admin")]
mod fixed_admin;
#[cfg(feature = "secure-channel")]
mod fixed_tls;
// The client's `dtls/` link, sealed by a pre-shared key the build states.
#[cfg(feature = "dtls")]
mod fixed_dtls;
// The channel library's arena, which every image with a sealed link reports.
#[cfg(any(feature = "secure-channel", feature = "dtls"))]
mod channel_arena;
#[cfg(feature = "mac-cyt4bf")]
mod mac_cyt4bf;
#[cfg(feature = "t1s-lan865x")]
mod mac_lan865x;
#[cfg(feature = "net-lwip-mac")]
mod net_lwip;
// The heap profile's board net: `Rc` links, a `Vec` zid. The fixed client reads the board's
// address and identity into arrays (`fixed_client`).
#[cfg(all(feature = "net-zephyr-sockets", not(storage_fixed)))]
mod net_zephyr;
#[cfg(any(feature = "spi-probe", feature = "t1s-lan865x"))]
mod spi_cyt4bf;
// The C ABI of the Zephyr Ethernet driver over the CYT4BF's MAC (`wz_zeth_driver.c`): the
// source is the component's, shared with every application that links the driver.
#[cfg(feature = "zeth-driver")]
#[path = "../../../zephyr-eth-wzmac/zeth_exports.rs"]
mod zeth_exports;
// The allocator over the kernel heap (`CONFIG_HEAP_MEM_POOL_SIZE` in prj.conf),
// the critical section over the kernel IRQ lock and the panic handler.
#[cfg(any(feature = "heap", feature = "client-node", feature = "heap-storage"))]
wz::runtime_zephyr::zephyr_image!();
// The same without the allocator: a build that allocates anywhere in its graph does not
// link, which is what the no-allocator link gate takes as its proof.
#[cfg(not(any(feature = "heap", feature = "client-node", feature = "heap-storage")))]
wz::runtime_zephyr::zephyr_image_no_heap!();

/// The snapshot of every session this image opens, whichever node it builds. The image's start is
/// the creator of its sessions, and this is where it resolves the snapshot: the build defaults
/// until the image reads a run-time document. A policy the image does not widen (Kconfig's
/// `WZ_POLICY_*_ALLOWS_*`) is one value on this target, and takes no byte.
pub fn resolve_policy() -> SessionPolicy {
    SessionPolicy::defaults()
}

/// The limits of every session this image opens, which the node's observer and the peer tables of
/// each session's slot are held to. The image's start is the creator of its sessions, and this is
/// where it resolves them: the build's values until the image reads a run-time document. A limit
/// the image does not widen is one value on this target, and takes no byte.
pub fn resolve_limits() -> SessionLimits {
    SessionLimits::defaults()
}

/// How often the node reads its stack's high-water mark. The read walks the whole
/// stack, so it is made a few times a second and not on every pass of the loop;
/// the mark persists, so a peak between two reads is not lost.
const STACK_CHECK_MS: u64 = 250;

/// The board's `CONFIG_SYS_CLOCK_TICKS_PER_SEC`, as this build was configured:
/// the `ZephyrClock` timebase.
const TICK_HZ: u32 = wz::runtime_zephyr::tick_hz_from_build!();

/// What an idle pass of the loop sleeps: one kernel tick, and no more than a
/// millisecond. The kernel rounds a sleep up to its tick, so a board that ticks at
/// 10 kHz is given its 100 microseconds and a board that ticks at 100 Hz is asked for
/// the millisecond it has always been asked for (and gets its tick, as before).
const IDLE_SLEEP_US: i32 = {
    let tick_us = 1_000_000 / TICK_HZ;
    if tick_us > 1_000 {
        1_000
    } else {
        tick_us as i32
    }
};

/// How many passes in a row may skip the sleep because the one before took a frame
/// in: a stream of frames cannot keep this thread from ever giving the CPU away. The
/// loops that skip a sleep are this file's and `fixed_node`'s; the fixed client's is
/// `wz_session_mcu::slot_node`'s, which sleeps only between two dials, and the fixed admin node
/// over Zephyr's sockets (`fixed_admin`) gives the kernel a tick on every pass, since its stack is
/// run by the kernel's threads and not polled from here.
#[cfg(not(any(all(role_client, storage_fixed), feature = "fixed-admin")))]
const BUSY_PASSES_MAX: u32 = 64;

/// The core clock this image was built for: the board's
/// `CONFIG_SYS_CLOCK_HW_CYCLES_PER_SEC`, from which the kernel derives every tick and
/// every busy wait, as the board's build handed it to cargo. Whether the core really
/// runs at it is checked at boot (`check_core_clock`).
const IMAGE_CORE_CLOCK_HZ: u32 = wz::runtime_zephyr::u32_from_build!("WZ_CORE_CLOCK_HZ");

/// Milliseconds since boot by the kernel's own tick count. Stage lines carry it so
/// that a bench can set it against a wall clock, which is the one check of the
/// board's time base that needs no instrument.
#[cfg(feature = "mac-cyt4bf")]
fn uptime_ms() -> u64 {
    ZephyrClock::<TICK_HZ>.now_us() / 1000
}

/// The port the node listens on: zenoh's default. Only the admin node listens; the
/// client dials. The admin node over the secure channel listens on a port of its own
/// (`fixed_admin::TLS_PORT`), since its datagram port is not one it has.
#[cfg(all(role_admin, not(feature = "fixed-admin")))]
const LISTEN_PORT: u16 = 7447;

/// The largest IP packet one Ethernet frame carries: the MTU of every interface
/// this node runs on (Zephyr's Ethernet interfaces, and the lwIP netif, whose
/// shim sets `mtu = 1500`).
const ETHERNET_MTU: usize = 1500;
/// The IPv4 header with no options, which is what lwIP and a host's stack send.
const IPV4_HEADER: usize = 20;
/// The UDP header.
const UDP_HEADER: usize = 8;

/// The largest UDP payload one Ethernet frame carries whole: 1500 - 20 - 8 = 1472. No batch is
/// longer: a router takes the smaller of its batch and the node's, so no datagram of the node's
/// sessions needs IP fragmentation, in either direction: lwIP copies a datagram it reassembles
/// (the receive pool's HW.35), and a fragment is not a frame whose UDP checksum the transmit
/// pool's HW.30 can check. A batch of 1500, as this was, let a full batch cross the link in two
/// fragments.
const BATCH_LIMIT: usize = ETHERNET_MTU - IPV4_HEADER - UDP_HEADER;

/// The shortest batch a node states (`CONFIG_WZ_BATCH_BYTES`' range): the handshake's longest
/// message, an InitAck with its cookie, is well under it.
const BATCH_FLOOR: u32 = 512;

/// The batch the node's sessions negotiate: `CONFIG_WZ_BATCH_BYTES`, as this build was
/// configured, between [`BATCH_FLOOR`] and [`BATCH_LIMIT`]. Its receive buffers are this big plus
/// the slack a link adds, so a board with a small heap pays for what its sessions carry, not for
/// the largest datagram UDP allows.
const BATCH_SIZE: u16 = {
    let batch = wz::runtime_zephyr::u32_from_build!("WZ_BATCH_BYTES");
    assert!(
        batch >= BATCH_FLOOR && batch as usize <= BATCH_LIMIT,
        "CONFIG_WZ_BATCH_BYTES is outside the batch a Zephyr Ethernet link carries"
    );
    batch as u16
};

/// Writes are PERMITTED on this node: upstream's default is to refuse, and the
/// node opts in, because being reconfigured is what it is for.
#[cfg(all(role_admin, not(storage_fixed)))]
static CONTROL: ConnectControl = ConnectControl::new(true);
#[cfg(all(role_admin, not(storage_fixed)))]
static STATUS: NodeStatus = NodeStatus::new(true);

/// What a board's network stack gives the node, beyond the links themselves.
#[cfg(not(storage_fixed))]
pub trait NodeNet {
    /// The links the node opens: one that accepts, one per endpoint it dials, each owned by its
    /// session.
    type Links: OwnedSetLinks + 'static;

    /// The node's links.
    fn links(&self) -> Rc<Self::Links>;

    /// The addresses the node advertises as its locators, as its interfaces hold them: one per
    /// link, IPv4 on lwIP, of the image's chosen family on Zephyr's stack. The accepting socket
    /// is bound on every interface, so a host reaches the node on whichever of them it shares a
    /// network with, and the node tells it all of them.
    fn addresses(&self) -> Vec<core::net::IpAddr>;

    /// The node's zenoh id: 1 to 16 bytes, unique per board on a network.
    fn zid(&self) -> Vec<u8>;

    /// One pass of the stack's own work. A stack that runs on its own threads
    /// (Zephyr's) has none; one polled from this thread (lwIP) moves its input
    /// and timers here. True when a frame came in, so the node has work the next pass
    /// should not wait for; a stack with no pass of its own answers false and the loop
    /// gives the CPU away every time, as it always did.
    fn pump(&mut self) -> bool {
        false
    }

    /// What an idle pass of the loop sleeps, in microseconds. A stack polled from this thread
    /// (lwIP) has nothing else that gives the CPU away, so the loop does: [`IDLE_SLEEP_US`].
    /// A stack whose links already wait for their sockets (Zephyr's: the session's pass polls
    /// its socket for up to a millisecond) answers 0, because a sleep on top of that is a delay
    /// a frame that arrives during it waits out, and on silicon it was measured: the time from
    /// the driver having a frame to the application reading it went from 64 to 97 us, varying,
    /// to a steady 45.
    fn idle_sleep_us(&self) -> i32 {
        IDLE_SLEEP_US
    }
}

/// zenoh 1.x's handshake shape, with a batch the MCU's receive slot holds whole, for a session
/// whose machines read `policy` and whose tables are held to `limits`.
#[cfg(not(storage_fixed))]
fn params(
    whatami: WhatAmI,
    zid: SessionZid,
    signing_key: &[u8],
    policy: &SessionPolicy,
    limits: &SessionLimits,
) -> SessionInitParams {
    SessionInitParams {
        whatami,
        zid,
        seq_num_res: wz_session_core::policy::SnResolution::Bits32,
        req_id_res: 2,
        batch_size: BATCH_SIZE,
        lease_ms: 10_000,
        keep_alive: wz_session_core::session_init_params::KeepAliveConf::PICO,
        initial_sn: 0,
        cookie: Vec::new(),
        region: None,
        tx_queue: wz_session_core::session_init_params::TxQueueConf::of_snapshot(policy, limits),
        link_rx: wz_session_core::session_init_params::LinkRxConf::default(),
        policy: *policy,
        limits: *limits,
        key_gate: wz_session_core::session_init_params::OutboundKeyGate::of_policy(policy),
        cookie_signing_key: SigningKey::new(signing_key.to_vec())
            .expect("32-byte key")
            .into(),
    }
}

#[cfg(all(role_admin, not(storage_fixed)))]
fn locator(address: core::net::IpAddr) -> String {
    format!("udp/{}", core::net::SocketAddr::new(address, LISTEN_PORT))
}

/// Assemble the node over `net` and run it. Returns only when it cannot start;
/// the value is the reason, as a nonzero code the C `main()` prints.
#[cfg(all(role_admin, not(storage_fixed)))]
fn run<N: NodeNet>(mut net: N) -> i32 {
    // The cookie-signing key is a secret, so it comes from the board's entropy
    // source and a board that cannot supply it stops the node: a predictable key
    // is worse than no node.
    let mut key = [0u8; 32];
    if ZephyrEntropy.try_fill_bytes(&mut key).is_err() {
        log(c"wz: FAIL - the board's entropy source could not fill the signing key");
        return 2;
    }

    let clock = ZephyrClock::<TICK_HZ>;
    let Some(runtime) = CoopRuntime::try_new(clock) else {
        log(c"wz: FAIL - the heap has no room for the runtime");
        return 2;
    };
    let Some(local) = CoopLocalSet::try_new(&runtime) else {
        log(c"wz: FAIL - the heap has no room for the local set");
        return 2;
    };
    let Ok(zid) = SessionZid::new(&net.zid()) else {
        log(c"wz: FAIL - the board's zid is not 1 to 16 bytes");
        return 2;
    };
    let zid_hex = zid_to_zenoh_hex(&zid);
    let locators: Vec<String> = net.addresses().into_iter().map(locator).collect();
    let policy = resolve_policy();
    let limits = resolve_limits();
    // The node's one source, the board's: every session it accepts or dials draws its
    // handshake's secrets from it, each through a handle on it.
    let Ok(entropy) = SessionEntropy::try_new(ZephyrEntropy) else {
        log(c"wz: FAIL - the heap has no room for the board's entropy source");
        return 2;
    };
    let accept_entropy = entropy.clone();
    let node = AdminNode::new(
        &local,
        net.links(),
        &CONTROL,
        &STATUS,
        NodeIdentity {
            zid_hex: zid_hex.clone(),
            whatami: "peer",
            version: String::from("wz-zephyr-admin-node"),
            locators: locators.clone(),
        },
        LISTEN_PORT,
        SessionTimeouts::from_build(),
        move || params(WhatAmI::Peer, zid, &key, &policy, &limits),
        // A link whose session the heap has no room for is left unaccepted.
        move || {
            Some((
                params(WhatAmI::Peer, zid, &key, &policy, &limits),
                accept_entropy.clone(),
            ))
        },
        entropy,
    );
    // A node whose observer refused its admin keys would run without its admin
    // space: stop instead, with the reason.
    let mut node = match node {
        Ok(node) => node,
        Err(_) => {
            log(c"wz: FAIL - the node's observer refused its admin queryable or config subscriber");
            return 3;
        }
    };
    // The line a lane (or a person at the console) waits for: who the node claims
    // to be and where it is, one locator per link.
    log_line(format!(
        "ZEPHYR-WZ-ADMIN READY {} {}",
        zid_hex,
        locators.join(" ")
    ));

    let mut reported = 0;
    let mut generation = None;
    // The node is the stack's only tenant, so its own reading of it is the one that
    // counts: a line when the peak grows, which a lane reads the last of.
    let mut stack = StackWatch::new();
    let mut next_stack_check_ms = 0u64;
    let mut busy_passes = 0u32;
    loop {
        local.run_until_idle();
        let worked = net.pump();
        let now_ms = clock.now_us() / 1000;
        node.tick(now_ms);
        if now_ms >= next_stack_check_ms {
            next_stack_check_ms = now_ms + STACK_CHECK_MS;
            if let Some(line) = stack.observe(stack_usage()) {
                log_line(line);
            }
        }

        // What a pass asks of the node's state is whether it changed, so a pass reads the
        // generation and the count, which copy nothing, and takes the lists only when one moved:
        // copying them on every pass was an allocation per string of every session and endpoint,
        // a few hundred thousand times a second on an idle node.
        if generation != Some(CONTROL.generation()) {
            let (written, endpoints) = CONTROL.endpoints();
            generation = Some(written);
            log_line(format!(
                "zephyr-admin-node: connect/endpoints = {endpoints:?}"
            ));
        }
        if STATUS.session_count() != reported {
            let sessions = STATUS.sessions();
            reported = sessions.len();
            for s in &sessions {
                log_line(format!(
                    "zephyr-admin-node: session with {} ({:?})",
                    s.peer_zid_hex, s.whatami
                ));
            }
            log_line(format!("zephyr-admin-node: {reported} session(s)"));
        }
        // The net stack's own threads, and the tick, need this thread's CPU. A pass that
        // took a frame in has work the next pass does at once (the session reads it and
        // answers), so it does not wait first, for at most BUSY_PASSES_MAX in a row.
        if worked && busy_passes < BUSY_PASSES_MAX {
            busy_passes += 1;
        } else {
            busy_passes = 0;
            let sleep_us = net.idle_sleep_us();
            if sleep_us > 0 {
                yield_us(sleep_us);
            }
        }
    }
}

/// The router the client node dials, as the build's Kconfig states it
/// (`CONFIG_WZ_CLIENT_ENDPOINT`, handed to cargo as `WZ_CLIENT_ENDPOINT`). Checked when this
/// compiles: an endpoint longer than a locator row does not build.
#[cfg(role_client)]
static ENDPOINTS: StaticEndpoints = StaticEndpoints::new(&[env!("WZ_CLIENT_ENDPOINT")]);

/// The identifier the client's keys carry: twelve hex digits, as zenoh-pico's comparison image
/// (`deploy/zephyr-pico-compare`) uses, so that a key and every message that names one are as
/// long in the two.
#[cfg(role_client)]
const NODE_ID: &str = "5a1c0ffee001";
/// The two keys the client answers, and the bodies it answers with, verbatim: they are the
/// admin node's `status/connect` and `config` documents, which the pico image answers the same.
/// The heap client and the fixed one answer the same two.
#[cfg(role_client)]
const STATUS_KEY: &str = "@/5a1c0ffee001/peer/status/connect";
#[cfg(role_client)]
const STATUS_BODY: &str = "{\"endpoints\":[],\"last_write\":null,\"permissions\":{\"write\":true}}";
#[cfg(role_client)]
const CONFIG_KEY: &str = "@/5a1c0ffee001/peer/config";
#[cfg(role_client)]
const CONFIG_BODY: &str =
    "{\"adminspace\":{\"permissions\":{\"write\":true}},\"connect\":{\"endpoints\":[]}}";

/// A queryable that answers every query with `body`, JSON, under the key the query asked
/// (`z_query_keyexpr`, as the pico image replies).
#[cfg(all(role_client, not(storage_fixed)))]
fn answer(body: &'static str) -> BoxedQuerySink {
    BoxedQuerySink::new(move |query, out| {
        let _ = out.send(AnswerParts::keyed_encoded(
            query.keyexpr,
            body.as_bytes(),
            Some((&EncodingHint::APPLICATION_JSON).into()),
        ));
    })
}

/// Assemble the client node over `net` and run it: a session towards the router of
/// `CONFIG_WZ_CLIENT_ENDPOINT`, two queryables declared on it, and the same loop as the admin
/// node's. Returns only when it cannot start.
#[cfg(all(role_client, not(storage_fixed)))]
fn run_client<N: NodeNet>(mut net: N) -> i32 {
    let mut key = [0u8; 32];
    if ZephyrEntropy.try_fill_bytes(&mut key).is_err() {
        log(c"wz: FAIL - the board's entropy source could not fill the signing key");
        return 2;
    }

    let clock = ZephyrClock::<TICK_HZ>;
    let Some(runtime) = CoopRuntime::try_new(clock) else {
        log(c"wz: FAIL - the heap has no room for the runtime");
        return 2;
    };
    let Some(local) = CoopLocalSet::try_new(&runtime) else {
        log(c"wz: FAIL - the heap has no room for the local set");
        return 2;
    };
    let Ok(zid) = SessionZid::new(&net.zid()) else {
        log(c"wz: FAIL - the board's zid is not 1 to 16 bytes");
        return 2;
    };
    let zid_hex = zid_to_zenoh_hex(&zid);
    let policy = resolve_policy();
    let limits = resolve_limits();
    let Ok(entropy) = SessionEntropy::try_new(ZephyrEntropy) else {
        log(c"wz: FAIL - the heap has no room for the board's entropy source");
        return 2;
    };
    let mut node = ClientNode::new(
        &local,
        net.links(),
        &ENDPOINTS,
        SessionTimeouts::from_build(),
        move || params(WhatAmI::Client, zid, &key, &policy, &limits),
        // The board's source, which every session the node dials draws its handshake's
        // secrets from.
        entropy,
    );
    if node.queryable(STATUS_KEY, answer(STATUS_BODY)).is_err()
        || node.queryable(CONFIG_KEY, answer(CONFIG_BODY)).is_err()
    {
        log(c"wz: FAIL - the node's observer refused a queryable");
        return 3;
    }
    log_line(format!(
        "ZEPHYR-WZ-CLIENT READY {} {} {}",
        NODE_ID,
        zid_hex,
        env!("WZ_CLIENT_ENDPOINT")
    ));

    let mut established = false;
    let mut stack = StackWatch::new();
    let mut next_stack_check_ms = 0u64;
    let mut busy_passes = 0u32;
    loop {
        local.run_until_idle();
        let worked = net.pump();
        let now_ms = clock.now_us() / 1000;
        node.tick(now_ms);
        if now_ms >= next_stack_check_ms {
            next_stack_check_ms = now_ms + STACK_CHECK_MS;
            if let Some(line) = stack.observe(stack_usage()) {
                log_line(line);
            }
        }
        // A line when the session comes and goes, which is all a lab waits for.
        if node.is_established() != established {
            established = !established;
            log_line(format!(
                "zephyr-wz-client: session {}",
                if established { "established" } else { "lost" }
            ));
        }
        // See the admin node's loop: a pass that took a frame in does not wait first, for at most
        // BUSY_PASSES_MAX in a row. The stack's own wait on a socket is what gives the CPU away
        // there, and between two dials of a router that is not up the node holds no socket: it
        // sleeps the tick itself then, or it spins above the network stack's threads and starves
        // them (the pings of a bench were dropped and delayed by seconds until it did).
        if worked && busy_passes < BUSY_PASSES_MAX {
            busy_passes += 1;
        } else {
            busy_passes = 0;
            let sleep_us = if node.holds_session() {
                net.idle_sleep_us()
            } else {
                IDLE_SLEEP_US
            };
            if sleep_us > 0 {
                yield_us(sleep_us);
            }
        }
    }
}

#[cfg(not(any(feature = "net-zephyr-sockets", feature = "net-lwip-mac")))]
compile_error!(
    "no network backend: CMakeLists.txt turns on exactly one `net-*` feature from the \
     board's CONFIG_WZ_NET_BACKEND_*"
);

#[cfg(all(feature = "net-zephyr-sockets", feature = "net-lwip-mac"))]
compile_error!(
    "two network backends: a node runs over one stack, and CMakeLists.txt turns on exactly \
     one `net-*` feature"
);

#[cfg(not(any(
    feature = "heap",
    feature = "client-node",
    feature = "fixed-memory",
    feature = "fixed-client",
    feature = "fixed-admin"
)))]
compile_error!(
    "no memory profile: `heap` (the growable admin node over the kernel heap, the default), \
     `client-node` (the growable client node, with the defaults off), `fixed-memory` (the \
     slot profile's admin node over lwIP and statics, with the defaults off), `fixed-client` \
     (the slot profile's client node over statics, with the defaults off) or `fixed-admin` \
     (the slot profile's admin node over Zephyr's sockets and the secure channel)"
);

#[cfg(all(feature = "fixed-admin", feature = "fixed-client"))]
compile_error!(
    "two nodes: the fixed-memory image over Zephyr's sockets is the admin node (`fixed-admin`) \
     or the client (`fixed-client`), and CMakeLists.txt turns on one from CONFIG_WZ_ROLE_*"
);

#[cfg(all(feature = "fixed-admin", feature = "lifecycle-declared"))]
compile_error!(
    "the admin node over Zephyr's sockets exists to be commanded in band: with \
     CONFIG_WZ_LIFECYCLE_DECLARED it binds no verb, and a build that declares its peers is the \
     lwIP admin node's"
);

#[cfg(all(feature = "tls", feature = "dtls"))]
compile_error!(
    "two sealed links: the client dials its router over `tls/` (`tls`) or over `dtls/`      (`dtls`), and CMakeLists.txt turns on one from CONFIG_WZ_TLS or CONFIG_WZ_DTLS"
);

#[cfg(all(feature = "fixed-client", feature = "client-node"))]
compile_error!(
    "two memory profiles for the client: it is `client-node` (the growable one) or \
     `fixed-client` (over statics), and CMakeLists.txt turns on one from CONFIG_WZ_FIXED_MEMORY"
);

#[cfg(all(feature = "client-node", feature = "admin-node"))]
compile_error!(
    "two nodes: a build is the admin node (`heap`) or the client node (`client-node`), and \
     CMakeLists.txt turns on one of them from CONFIG_WZ_NODE_*"
);

#[cfg(all(feature = "client-node", not(feature = "net-zephyr-sockets")))]
compile_error!(
    "the client node runs over Zephyr's sockets: it needs CONFIG_WZ_NET_BACKEND_ZEPHYR_SOCKETS"
);

#[cfg(all(feature = "fixed-memory", not(feature = "net-lwip-mac")))]
compile_error!(
    "the fixed-memory admin node is the lwIP one (its listener is lwIP's); over Zephyr's \
     sockets the fixed-memory node is the client, `fixed-client`"
);

#[cfg(all(feature = "net-lwip-mac", not(feature = "mac-cyt4bf")))]
compile_error!(
    "the lwIP backend needs a MAC: CMakeLists.txt turns on the `mac-*` feature of CONFIG_WZ_MAC_*"
);

#[cfg(all(feature = "spi-probe", not(feature = "mac-cyt4bf")))]
compile_error!("the SPI probe is the CYT4BF kit's: it needs the `mac-cyt4bf` feature's board");

#[cfg(all(feature = "t1s-lan865x", not(feature = "mac-cyt4bf")))]
compile_error!(
    "the 10BASE-T1S interface is the CYT4BF kit's: it needs the `mac-cyt4bf` feature's board"
);

#[cfg(all(feature = "spi-probe", feature = "t1s-lan865x"))]
compile_error!(
    "the SPI probe and the 10BASE-T1S interface both open SCB3: a build has one of them"
);

/// Read the identity registers of whatever is plugged into the kit's MikroBUS
/// socket and log them. Read-only: three control reads. `OA_ID` (the interface
/// version) and `OA_PHYID` (the PHY's vendor, model and revision) are the standard
/// registers every TC6 device has at the same addresses, so those two work on a
/// chip nothing here knows.
///
/// The third, `DEVID`, is the LAN8650/1's own and means nothing on another chip
/// (the line says only what was read). It is there because `OA_PHYID` cannot do
/// the job it appears to: on the LAN8650/1 it reflects the integrated PHY's
/// clause 22 ID, so it names neither the product nor its silicon revision (the
/// errata, item s1). The register that does is `DEVID`, memory map selector 10,
/// address 0x0094: `MODEL` in bits 19:4 (0x8650 is the LAN8650, 0x8651 the
/// LAN8651) and `REV` in bits 3:0 (1 is product revision B0, 2 is B1).
///
/// What a lab does with it: plug the expansion board in, flash this, and read the
/// lines. A device that answers gives its identity; one that does not gives the way
/// it did not (a read of all zeros or all ones is a bus nobody drives, a header
/// echo that does not match is a device that is not speaking the interface).
/// Either is a fact about the board that no document had to supply.
///
/// SPI mode 0 and eight-bit elements are how Zephyr's own TC6 chip driver opens its
/// device (it passes only the word size, so no clock polarity or phase flag), and
/// the rate is `CONFIG_WZ_SPI_PROBE_HZ`, which is a probe's, kept well under any
/// TC6 chip's limit: this reads an identity and moves no frame.
#[cfg(feature = "spi-probe")]
fn probe_tc6() {
    use wz::runtime_zephyr::u32_from_build;
    use wz_oa_tc6::proto::{std_reg, Reg};
    use wz_oa_tc6::{ChunkSize, Tc6};
    use wz_spi_scb::SpiMode;

    const PROBE_HZ: u32 = u32_from_build!("WZ_SPI_PROBE_HZ");
    /// `DEVID` of the LAN8650/1 (data sheet DS60001734, register description
    /// "Device Identification"; errata DS80001075 item s1 names the address and
    /// the memory map selector).
    const LAN865X_DEVID: Reg = Reg::new(10, 0x0094);

    let (spi, rate) = match spi_cyt4bf::open(SpiMode::Mode0, PROBE_HZ) {
        Ok(opened) => opened,
        Err(why) => {
            log(why);
            return;
        }
    };
    log_args(format_args!(
        "wz: spi probe: SCB3, mode 0, {} Hz (divider {}, oversample {})",
        rate.achieved_hz, rate.divider, rate.oversample
    ));
    let mut tc6 = Tc6::new(spi, ChunkSize::B64);
    for (name, reg) in [("OA_ID", std_reg::ID), ("OA_PHYID", std_reg::PHYID)] {
        match tc6.reg_read(reg) {
            Ok(value) => log_args(format_args!("wz: spi probe: {name} = {value:#010x}")),
            Err(why) => log_args(format_args!("wz: spi probe: {name} not read: {why:?}")),
        }
    }
    match tc6.reg_read(LAN865X_DEVID) {
        Ok(value) => log_args(format_args!(
            "wz: spi probe: DEVID = {value:#010x} (MODEL {:#06x}, REV {})",
            (value >> 4) & 0xFFFF,
            value & 0xF
        )),
        Err(why) => log_args(format_args!("wz: spi probe: DEVID not read: {why:?}")),
    }
    log_args(format_args!(
        "wz: spi probe: done (kernel uptime {} ms)",
        uptime_ms()
    ));
}

/// Bring the board's network up and run the node over it.
#[cfg(all(feature = "net-zephyr-sockets", role_client, storage_fixed))]
fn start() -> i32 {
    fixed_client::run()
}

/// Bring the board's network up and run the node over it.
#[cfg(feature = "fixed-admin")]
fn start() -> i32 {
    fixed_admin::run()
}

/// Bring the board's network up and run the node over it.
#[cfg(all(feature = "net-zephyr-sockets", not(storage_fixed)))]
fn start() -> i32 {
    match net_zephyr::ZephyrNet::bring_up() {
        #[cfg(role_admin)]
        Ok(net) => run(net),
        #[cfg(all(role_client, not(storage_fixed)))]
        Ok(net) => run_client(net),
        Err(why) => {
            log(why);
            1
        }
    }
}

/// The address the build gave the onboard port's MAC, when it was given one
/// (CONFIG_WZ_MAC_SOURCE_EXPLICIT). A build that was not draws one at every
/// start: there is no value it falls back to, because one every build shares is
/// one two boards on a network would both answer to.
#[cfg(all(feature = "net-lwip-mac", feature = "mac-cyt4bf"))]
const GIVEN_MAC: Option<[u8; 6]> = match option_env!("WZ_MAC_ADDRESS") {
    Some(text) => Some(wz::runtime_zephyr::parse_mac(text)),
    None => None,
};

/// The onboard port's addresses, from the board's Kconfig.
#[cfg(all(feature = "net-lwip-mac", feature = "mac-cyt4bf"))]
const ADDRESSING: net_lwip::Addressing = net_lwip::Addressing {
    address: wz::runtime_zephyr::ipv4_from_build!("WZ_STATIC_IPV4"),
    netmask: wz::runtime_zephyr::ipv4_from_build!("WZ_STATIC_NETMASK"),
    gateway: wz::runtime_zephyr::ipv4_from_build!("WZ_STATIC_GATEWAY"),
};

/// The 10BASE-T1S interface as a second port of the node: its station address
/// (given by the build or drawn, and never the onboard port's), its chip, and its
/// addresses from the board's Kconfig.
///
/// The two interfaces must not sit on one network, and when both addresses are given
/// they must differ; a build that breaks either does not compile, so the node never
/// runs with an interface the stack cannot tell from the other.
#[cfg(all(
    feature = "net-lwip-mac",
    feature = "mac-cyt4bf",
    feature = "t1s-lan865x"
))]
fn add_t1s(
    net: &mut net_lwip::LwipMacNet,
    onboard_station: [u8; 6],
) -> Result<(), &'static core::ffi::CStr> {
    use net_lwip::Addressing;
    use wz::runtime_zephyr::{
        ipv4_from_build, ipv4_networks_overlap, mac_addresses_equal, parse_mac,
        random_station_address,
    };

    const GIVEN_T1S_MAC: Option<[u8; 6]> = match option_env!("WZ_T1S_MAC_ADDRESS") {
        Some(text) => Some(parse_mac(text)),
        None => None,
    };
    const T1S_ADDRESSING: Addressing = Addressing {
        address: ipv4_from_build!("WZ_T1S_IPV4"),
        netmask: ipv4_from_build!("WZ_T1S_NETMASK"),
        gateway: ipv4_from_build!("WZ_T1S_GATEWAY"),
    };
    const _: () = assert!(
        !ipv4_networks_overlap(
            ADDRESSING.address,
            ADDRESSING.netmask,
            T1S_ADDRESSING.address,
            T1S_ADDRESSING.netmask
        ),
        "the 10BASE-T1S interface is on the onboard port's network: CONFIG_WZ_T1S_IPV4 and \
         CONFIG_WZ_STATIC_IPV4 must be on different networks"
    );
    const _: () = {
        if let (Some(onboard), Some(t1s)) = (GIVEN_MAC, GIVEN_T1S_MAC) {
            assert!(
                !mac_addresses_equal(onboard, t1s),
                "the 10BASE-T1S interface has the onboard port's station address"
            );
        }
    };

    let station = match GIVEN_T1S_MAC {
        Some(given) => given,
        None => random_station_address(&mut ZephyrEntropy).map_err(|_| {
            c"wz: FAIL - the board's entropy source could not make the 10BASE-T1S station address"
        })?,
    };
    if mac_addresses_equal(station, onboard_station) {
        // Two draws of 46 bits agreeing: not a thing to run on, and not one to retry
        // until it is hidden.
        return Err(c"wz: FAIL - the 10BASE-T1S station address is the onboard port's");
    }
    log_args(format_args!(
        "wz: 10BASE-T1S station address {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x} ({})",
        station[0],
        station[1],
        station[2],
        station[3],
        station[4],
        station[5],
        if GIVEN_T1S_MAC.is_some() {
            "given"
        } else {
            "drawn at this boot"
        }
    ));
    let mac = mac_lan865x::open(station)?;
    net.add_port(mac, T1S_ADDRESSING)
}

/// The lwIP backend over the CYT4BF's ETH0. Every board value comes from the
/// environment the board's build sets (Kconfig): the addresses, the MAC address,
/// the reference clock and how long to wait for a link.
#[cfg(all(feature = "net-lwip-mac", feature = "mac-cyt4bf"))]
fn start() -> i32 {
    use net_lwip::LwipMacNet;
    use wz::runtime_zephyr::{random_station_address, u32_from_build};
    use wz_eth_mac_cyt4bf::RefClock;

    // 0 says the PHY supplies the reference clock; anything else is the divider of
    // the internal PLL the MAC supplies it from.
    const REF_CLOCK_DIVIDER: u32 = u32_from_build!("WZ_REF_CLOCK_DIVIDER");
    const LINK_WAIT_MS: u32 = u32_from_build!("WZ_LINK_WAIT_MS");

    let ref_clock = match REF_CLOCK_DIVIDER {
        0 => RefClock::External,
        divider => RefClock::InternalPll {
            divider: divider.min(u16::MAX as u32) as u16,
        },
    };
    let station = match GIVEN_MAC {
        Some(given) => given,
        None => match random_station_address(&mut ZephyrEntropy) {
            Ok(drawn) => drawn,
            Err(_) => {
                log(c"wz: FAIL - the board's entropy source could not make a station address");
                return 1;
            }
        },
    };
    log_args(format_args!(
        "wz: station address {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x} ({})",
        station[0],
        station[1],
        station[2],
        station[3],
        station[4],
        station[5],
        if GIVEN_MAC.is_some() {
            "given"
        } else {
            "drawn at this boot"
        }
    ));
    // What is on the MikroBUS socket, read before the network is started: a probe
    // that logs and returns, which is why it needs no link and no clock.
    #[cfg(feature = "spi-probe")]
    probe_tc6();
    let mac = match mac_cyt4bf::open(station, ref_clock, LINK_WAIT_MS) {
        Ok(mac) => mac,
        Err(why) => {
            log(why);
            return 1;
        }
    };
    let mut net = LwipMacNet::start();
    if let Err(why) = net.add_port(mac, ADDRESSING) {
        log(why);
        return 1;
    }
    // The second interface goes in after the onboard one: the node's id is the first
    // port's station address, and the default route belongs to the first port with a
    // gateway, so the order is what keeps both from moving when this one is added.
    #[cfg(feature = "t1s-lan865x")]
    if let Err(why) = add_t1s(&mut net, station) {
        log(why);
        return 1;
    }
    #[cfg(not(storage_fixed))]
    return run(net);
    // S9c -- the same node over the statics of `fixed_node`.
    #[cfg(all(role_admin, storage_fixed, not(feature = "fixed-tcp")))]
    return fixed_node::run(net);
    // The same node with its links on `tcp/` (`fixed_tcp`).
    #[cfg(all(role_admin, storage_fixed, feature = "fixed-tcp"))]
    fixed_tcp::run(net)
}

/// What `wz_app_main` returns when the core does not run at the clock the image
/// was built for.
const CORE_CLOCK_MISMATCH: i32 = 3;

/// Does the core run at the clock the image assumes? Logs what it found, and returns
/// the code to stop with when it does not.
///
/// This is the first thing the node does, before anything that waits: a core that
/// runs at 8 MHz where 350 MHz was assumed (a CM0+ image that started the M7 without
/// bringing the clock tree up) makes every wait last tens of times what it was asked
/// to, and the node then prints nothing for minutes. A board that cannot read its
/// clock says nothing here, so the console of an emulated board is unchanged.
fn check_core_clock() -> Option<i32> {
    // The CYT4BF's hook reads clock registers, so a reading of nothing is news there;
    // elsewhere it is the ordinary answer.
    let board_reads_clock = cfg!(feature = "mac-cyt4bf");
    match assess_core_clock(core_clock_hz(), IMAGE_CORE_CLOCK_HZ, board_reads_clock) {
        CoreClockOutcome::Silent => None,
        CoreClockOutcome::Report(line) => {
            line.with_parts(log_parts);
            None
        }
        CoreClockOutcome::Stop(line) => {
            line.with_parts(log_parts);
            Some(CORE_CLOCK_MISMATCH)
        }
    }
}

/// Entry point the Zephyr C `main()` calls. Returns nonzero only when the node
/// could not start; a running node never returns.
#[no_mangle]
pub extern "C" fn wz_app_main() -> i32 {
    if let Some(stop) = check_core_clock() {
        return stop;
    }
    start()
}
