// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
// GENERATED from deploy/wz-config.toml by scripts/lib/wz_config.py --emit rust-limits.
// Do not edit: `wz_config.py --check` fails when this file is stale.

//! The value of each limit as the code reads it: the number the build's environment states
//! as `WZ_LIMIT_<NAME>`, or the declared default when it states none. The names the code uses
//! are bound to these in `caps.rs`, beside the documentation of each.

use super::limit;

const _: () = assert!(
    option_env!("WZ_LIMIT_PAYLOAD_SMALL_BLOCK_BYTES").is_none(),
    "PAYLOAD_SMALL_BLOCK_BYTES is retired: the payload memory is one arena, stated in bytes as HELD_PAYLOAD_BYTES"
);

const _: () = assert!(
    option_env!("WZ_LIMIT_PAYLOAD_MEDIUM_BLOCK_BYTES").is_none(),
    "PAYLOAD_MEDIUM_BLOCK_BYTES is retired: the payload memory is one arena, stated in bytes as HELD_PAYLOAD_BYTES"
);

const _: () = assert!(
    option_env!("WZ_LIMIT_HELD_SMALL_PAYLOAD_BLOCKS").is_none(),
    "HELD_SMALL_PAYLOAD_BLOCKS is retired: the payload memory is one arena, stated in bytes as HELD_PAYLOAD_BYTES"
);

const _: () = assert!(
    option_env!("WZ_LIMIT_HELD_MEDIUM_PAYLOAD_BLOCKS").is_none(),
    "HELD_MEDIUM_PAYLOAD_BLOCKS is retired: the payload memory is one arena, stated in bytes as HELD_PAYLOAD_BYTES"
);

const _: () = assert!(
    option_env!("WZ_LIMIT_HELD_LARGE_PAYLOAD_BLOCKS").is_none(),
    "HELD_LARGE_PAYLOAD_BLOCKS is retired: the payload memory is one arena, stated in bytes as HELD_PAYLOAD_BYTES"
);

const _: () = assert!(
    option_env!("WZ_LIMIT_CALLBACK_THREADS").is_none(),
    "CALLBACK_THREADS is retired: each thread marks its own callbacks, so no count bounds the threads inside them"
);

/// The default of a limit in a zenoh preset's build (`zenoh_build`, `zenoh_preset`):
/// `zenoh` in a session core built with `limits-zenoh`, else the declared `own`.
const fn zenoh_or(zenoh: usize, own: usize) -> usize {
    if cfg!(feature = "limits-zenoh") {
        zenoh
    } else {
        own
    }
}

/// The default of a limit zenoh-pico bounds itself (`pico_preset`): that bound in a session core
/// that serves the pico ABI alone, as its Kconfig defaults to it, else the declared `own`.
const fn pico_or(pico: usize, own: usize) -> usize {
    if cfg!(wz_limits_pico) {
        pico
    } else {
        own
    }
}

/// The default of a limit in a build for a target with no operating system (`no_os`): `no_os`
/// on such a target, a microcontroller's image however it is built, and in a build that takes
/// such an image's fixed tables (`bounded-heapless`), whose rows lie by value in the session;
/// else the declared `own`.
const fn no_os_or(no_os: usize, own: usize) -> usize {
    if cfg!(any(target_os = "none", feature = "bounded-heapless")) {
        no_os
    } else {
        own
    }
}

/// The default of a limit in a build for a target of 32-bit addresses (`narrow`), whose process
/// has few to spare for what a session reserves; else the declared `own`.
const fn narrow_or(narrow: usize, own: usize) -> usize {
    if cfg!(target_pointer_width = "64") {
        own
    } else {
        narrow
    }
}

/// `value`, raised to `each` of `of` and `plus` more: what a derived limit the build states no
/// value of holds at the least.
const fn raised(value: usize, of: usize, each: usize, plus: usize) -> usize {
    let least = of.saturating_mul(each).saturating_add(plus);
    if value < least {
        least
    } else {
        value
    }
}

pub(super) const MAX_KEYEXPR_BYTES: usize = limit(option_env!("WZ_LIMIT_MAX_KEYEXPR_BYTES"), 256);
pub(super) const KEY_ARENA_BYTES: usize = limit(
    option_env!("WZ_LIMIT_KEY_ARENA_BYTES"),
    no_os_or(11984, 16777216),
);
#[cfg(feature = "commit-rows")]
pub(super) const OPEN_COMMITTED_ROWS: usize =
    limit(option_env!("WZ_LIMIT_OPEN_COMMITTED_ROWS"), 4294967295);
// Only a build with commit-rows has it: one without it states none.
#[cfg(not(feature = "commit-rows"))]
const _: () = assert!(
    option_env!("WZ_LIMIT_OPEN_COMMITTED_ROWS").is_none(),
    "OPEN_COMMITTED_ROWS is stated for a build without commit-rows, which has no such limit"
);
pub(super) const MAX_SUBSCRIPTIONS: usize = limit(option_env!("WZ_LIMIT_MAX_SUBSCRIPTIONS"), 100);
pub(super) const MATCH_MEMO_SLOTS: usize = limit(option_env!("WZ_LIMIT_MATCH_MEMO_SLOTS"), 8);
pub(super) const MATCH_MEMO_FIXED_SLOTS: usize =
    limit(option_env!("WZ_LIMIT_MATCH_MEMO_FIXED_SLOTS"), 0);
pub(super) const MATCH_MEMO_KEY_BYTES: usize =
    limit(option_env!("WZ_LIMIT_MATCH_MEMO_KEY_BYTES"), 64);
pub(super) const DELIVERY_LANE_EVENTS: usize =
    limit(option_env!("WZ_LIMIT_DELIVERY_LANE_EVENTS"), 64);
pub(super) const DELIVERY_LANE_BYTES: usize =
    limit(option_env!("WZ_LIMIT_DELIVERY_LANE_BYTES"), 65536);
pub(super) const DELIVERY_LANE_CALLBACKS: usize =
    limit(option_env!("WZ_LIMIT_DELIVERY_LANE_CALLBACKS"), 256);
pub(super) const MAX_QUERYABLES: usize = limit(option_env!("WZ_LIMIT_MAX_QUERYABLES"), 100);
pub(super) const LINK_TX_BATCHES: usize = limit(option_env!("WZ_LIMIT_LINK_TX_BATCHES"), 1);
pub(super) const LINK_RX_BATCHES: usize = limit(option_env!("WZ_LIMIT_LINK_RX_BATCHES"), 1);
pub(super) const MAX_HISTORY_QUERYABLES: usize =
    limit(option_env!("WZ_LIMIT_MAX_HISTORY_QUERYABLES"), 0);
pub(super) const MAX_PENDING_QUERIES: usize = limit(
    option_env!("WZ_LIMIT_MAX_PENDING_QUERIES"),
    no_os_or(24, 1024),
);
pub(super) const LINK_NOTED_REQUESTS: usize =
    limit(option_env!("WZ_LIMIT_LINK_NOTED_REQUESTS"), 16);
pub(super) const MAX_DECL_OBSERVERS: usize = limit(option_env!("WZ_LIMIT_MAX_DECL_OBSERVERS"), 8);
pub(super) const MAX_LIVELINESS_SUBSCRIPTIONS: usize = limit(
    option_env!("WZ_LIMIT_MAX_LIVELINESS_SUBSCRIPTIONS"),
    no_os_or(8, 100),
);
pub(super) const MAX_LOCAL_TOKENS: usize =
    limit(option_env!("WZ_LIMIT_MAX_LOCAL_TOKENS"), no_os_or(8, 100));
pub(super) const MAX_PUBLISHERS: usize =
    limit(option_env!("WZ_LIMIT_MAX_PUBLISHERS"), no_os_or(100, 1000));
pub(super) const MAX_QUERIERS: usize = limit(option_env!("WZ_LIMIT_MAX_QUERIERS"), 16);
pub(super) const MAX_MATCHING_LISTENERS: usize =
    limit(option_env!("WZ_LIMIT_MAX_MATCHING_LISTENERS"), 16);
pub(super) const MAX_DECL_WATCHES: usize = limit(option_env!("WZ_LIMIT_MAX_DECL_WATCHES"), 4);
pub(super) const PLAN_SLOTS: usize = limit(option_env!("WZ_LIMIT_PLAN_SLOTS"), 4);
pub(super) const MAX_TRANSPORT_EVENTS_LISTENERS: usize =
    limit(option_env!("WZ_LIMIT_MAX_TRANSPORT_EVENTS_LISTENERS"), 4);
pub(super) const MAX_LINK_EVENTS_LISTENERS: usize =
    limit(option_env!("WZ_LIMIT_MAX_LINK_EVENTS_LISTENERS"), 4);
pub(super) const MAX_DECLARED_KEYEXPRS: usize = limit(
    option_env!("WZ_LIMIT_MAX_DECLARED_KEYEXPRS"),
    no_os_or(332, 4096),
);
pub(super) const HELD_SESSIONS: usize = limit(option_env!("WZ_LIMIT_HELD_SESSIONS"), 4);
pub(super) const ENGINE_ROWS: usize = limit(option_env!("WZ_LIMIT_ENGINE_ROWS"), 256);
pub(super) const HELD_COMMITTED_SLOTS: usize =
    limit(option_env!("WZ_LIMIT_HELD_COMMITTED_SLOTS"), 4294967295);
pub(super) const HELD_SAMPLES: usize =
    limit(option_env!("WZ_LIMIT_HELD_SAMPLES"), no_os_or(18, 16384));
pub(super) const HELD_REPLIES: usize =
    limit(option_env!("WZ_LIMIT_HELD_REPLIES"), no_os_or(18, 16384));
pub(super) const HELD_QUERIES: usize =
    limit(option_env!("WZ_LIMIT_HELD_QUERIES"), no_os_or(18, 16384));
pub(super) const HELD_CONFIGS: usize = limit(option_env!("WZ_LIMIT_HELD_CONFIGS"), 8);
pub(super) const HELD_HELLOS: usize = limit(option_env!("WZ_LIMIT_HELD_HELLOS"), 16);
pub(super) const HELD_PAYLOAD_BYTES: usize = limit(
    option_env!("WZ_LIMIT_HELD_PAYLOAD_BYTES"),
    no_os_or(137024, 67108864),
);
pub(super) const HELD_ENCODINGS: usize = limit(option_env!("WZ_LIMIT_HELD_ENCODINGS"), 16);
pub(super) const MAX_ENCODING_SCHEMA_BYTES: usize =
    limit(option_env!("WZ_LIMIT_MAX_ENCODING_SCHEMA_BYTES"), 255);
pub(super) const CONFIG_ENTRIES: usize = limit(option_env!("WZ_LIMIT_CONFIG_ENTRIES"), 32);
pub(super) const SCOUT_HELLO_LOCATORS: usize =
    limit(option_env!("WZ_LIMIT_SCOUT_HELLO_LOCATORS"), 8);
pub(super) const SCOUT_RECORD_BYTES: usize = limit(
    option_env!("WZ_LIMIT_SCOUT_RECORD_BYTES"),
    PICO_UNICAST_BATCH_BYTES,
);
pub(super) const CONFIG_DOCUMENT_DEPTH: usize =
    limit(option_env!("WZ_LIMIT_CONFIG_DOCUMENT_DEPTH"), 16);
pub(super) const CONFIG_TEXT_BYTES: usize = limit(option_env!("WZ_LIMIT_CONFIG_TEXT_BYTES"), 16384);
pub(super) const MAX_INBOUND_SUB_INTERESTS: usize = limit(
    option_env!("WZ_LIMIT_MAX_INBOUND_SUB_INTERESTS"),
    no_os_or(16, 4096),
);
#[cfg(feature = "keyexpr-declare-on-interest")]
pub(super) const MAX_INBOUND_KEY_INTERESTS: usize =
    limit(option_env!("WZ_LIMIT_MAX_INBOUND_KEY_INTERESTS"), 16);
// Only a build with keyexpr-declare-on-interest has it: one without it states none.
#[cfg(not(feature = "keyexpr-declare-on-interest"))]
const _: () = assert!(
    option_env!("WZ_LIMIT_MAX_INBOUND_KEY_INTERESTS").is_none(),
    "MAX_INBOUND_KEY_INTERESTS is stated for a build without keyexpr-declare-on-interest, which has no such limit"
);
pub(super) const MAX_PEER_KEYEXPR_ALIASES: usize = limit(
    option_env!("WZ_LIMIT_MAX_PEER_KEYEXPR_ALIASES"),
    no_os_or(16, 65535),
);
pub(super) const MAX_SHARED_KEY_IDS: usize = limit(option_env!("WZ_LIMIT_MAX_SHARED_KEY_IDS"), 256);
pub(super) const STATS_KEY_SERIES: usize = limit(option_env!("WZ_LIMIT_STATS_KEY_SERIES"), 8);
pub(super) const MAX_REMOTE_DECLS: usize = limit(
    option_env!("WZ_LIMIT_MAX_REMOTE_DECLS"),
    no_os_or(16, 65535),
);
pub(super) const MAX_PENDING_REPLIES: usize = limit(
    option_env!("WZ_LIMIT_MAX_PENDING_REPLIES"),
    no_os_or(8, 1024),
);
pub(super) const MAX_PENDING_FINALS: usize = limit(
    option_env!("WZ_LIMIT_MAX_PENDING_FINALS"),
    no_os_or(8, 1024),
);
pub(super) const MAX_REPLY_PAYLOAD_BYTES: usize =
    limit(option_env!("WZ_LIMIT_MAX_REPLY_PAYLOAD_BYTES"), 1024);
pub(super) const MAX_ADMIN_REPLY_BYTES: usize =
    limit(option_env!("WZ_LIMIT_MAX_ADMIN_REPLY_BYTES"), 1024);
pub(super) const MAX_ADMIN_LOCATORS: usize = limit(option_env!("WZ_LIMIT_MAX_ADMIN_LOCATORS"), 4);
pub(super) const MAX_ADMIN_SESSION_LINKS: usize =
    limit(option_env!("WZ_LIMIT_MAX_ADMIN_SESSION_LINKS"), 2);
pub(super) const MAX_MULTICAST_REPLIES: usize =
    limit(option_env!("WZ_LIMIT_MAX_MULTICAST_REPLIES"), 8);
pub(super) const MAX_TASKS: usize = limit(option_env!("WZ_LIMIT_MAX_TASKS"), pico_or(11, 16));
pub(super) const MAX_TIMERS: usize = limit(option_env!("WZ_LIMIT_MAX_TIMERS"), 16);
pub(super) const MOST_RECEIVE_OWNERS: usize =
    limit(option_env!("WZ_LIMIT_MOST_RECEIVE_OWNERS"), 16);
pub(super) const MAX_TICKERS: usize = limit(option_env!("WZ_LIMIT_MAX_TICKERS"), 16);
pub(super) const MAX_GATED_PUBLISHERS: usize =
    limit(option_env!("WZ_LIMIT_MAX_GATED_PUBLISHERS"), 4);
pub(super) const MAX_GATED_LINKS: usize = limit(option_env!("WZ_LIMIT_MAX_GATED_LINKS"), 8);
pub(super) const GROUP_READS_PER_MOVE: usize =
    limit(option_env!("WZ_LIMIT_GROUP_READS_PER_MOVE"), 16);
pub(super) const GROUP_RECEIVE_BURST: usize =
    limit(option_env!("WZ_LIMIT_GROUP_RECEIVE_BURST"), 16);
pub(super) const ADVANCED_CACHE_BYTES: usize = limit(
    option_env!("WZ_LIMIT_ADVANCED_CACHE_BYTES"),
    no_os_or(1632, 4194304),
);
pub(super) const MAX_ADVANCED_PUBLISHERS: usize = limit(
    option_env!("WZ_LIMIT_MAX_ADVANCED_PUBLISHERS"),
    no_os_or(8, narrow_or(32, 100)),
);
pub(super) const MAX_ADVANCED_SUBSCRIBERS: usize = limit(
    option_env!("WZ_LIMIT_MAX_ADVANCED_SUBSCRIBERS"),
    no_os_or(8, narrow_or(32, 100)),
);
pub(super) const MAX_SAMPLE_MISS_LISTENERS: usize =
    limit(option_env!("WZ_LIMIT_MAX_SAMPLE_MISS_LISTENERS"), 4);
pub(super) const MAX_ADVANCED_SOURCES: usize = limit(
    option_env!("WZ_LIMIT_MAX_ADVANCED_SOURCES"),
    no_os_or(16, 1024),
);
pub(super) const ADVANCED_SUBSCRIBER_PENDING_BYTES: usize = limit(
    option_env!("WZ_LIMIT_ADVANCED_SUBSCRIBER_PENDING_BYTES"),
    no_os_or(1632, 1048576),
);
pub(super) const MAX_LOCATOR_LEN: usize =
    limit(option_env!("WZ_LIMIT_MAX_LOCATOR_LEN"), no_os_or(64, 270));
pub(super) const MAX_GROUP_ENDPOINT_LEN: usize =
    limit(option_env!("WZ_LIMIT_MAX_GROUP_ENDPOINT_LEN"), 96);
pub(super) const MAX_RAWETH_ENDPOINT_LEN: usize =
    limit(option_env!("WZ_LIMIT_MAX_RAWETH_ENDPOINT_LEN"), 160);
pub(super) const MAX_GROUP_MEMBERS: usize = limit(
    option_env!("WZ_LIMIT_MAX_GROUP_MEMBERS"),
    no_os_or(32, 1000),
);
pub(super) const MAX_SESSION_GROUPS: usize = limit(option_env!("WZ_LIMIT_MAX_SESSION_GROUPS"), 4);
pub(super) const MAX_MEMBER_KEYEXPRS: usize = limit(
    option_env!("WZ_LIMIT_MAX_MEMBER_KEYEXPRS"),
    no_os_or(16, 65535),
);
pub(super) const MAX_GOSSIP_NODES: usize = limit(option_env!("WZ_LIMIT_MAX_GOSSIP_NODES"), 16);
pub(super) const MAX_GOSSIP_LOCATORS: usize = limit(option_env!("WZ_LIMIT_MAX_GOSSIP_LOCATORS"), 4);
pub(super) const MAX_SCOUT_INTERFACES: usize =
    limit(option_env!("WZ_LIMIT_MAX_SCOUT_INTERFACES"), 10);
pub(super) const MAX_STATIC_CONNECT: usize = limit(option_env!("WZ_LIMIT_MAX_STATIC_CONNECT"), 8);
pub(super) const LINK_INTERFACES: usize = limit(option_env!("WZ_LIMIT_LINK_INTERFACES"), 4);
pub(super) const LINK_INTERFACE_NAME_BYTES: usize =
    limit(option_env!("WZ_LIMIT_LINK_INTERFACE_NAME_BYTES"), 40);
pub(super) const LINK_COMMON_NAME_BYTES: usize =
    limit(option_env!("WZ_LIMIT_LINK_COMMON_NAME_BYTES"), 256);
pub(super) const MAX_FACE_LINKS: usize = limit(option_env!("WZ_LIMIT_MAX_FACE_LINKS"), 8);
pub(super) const MAX_PEER_NODES: usize = limit(option_env!("WZ_LIMIT_MAX_PEER_NODES"), 0);
pub(super) const MAX_FACES: usize = limit(option_env!("WZ_LIMIT_MAX_FACES"), pico_or(10, 1000));
pub(super) const MAX_ACCEPT_PENDING: usize =
    limit(option_env!("WZ_LIMIT_MAX_ACCEPT_PENDING"), pico_or(1, 100));
pub(super) const ROUTER_MAX_SUBSCRIBERS: usize =
    limit(option_env!("WZ_LIMIT_ROUTER_MAX_SUBSCRIBERS"), 64);
pub(super) const ROUTER_MAX_QUERYABLES: usize =
    limit(option_env!("WZ_LIMIT_ROUTER_MAX_QUERYABLES"), 64);
pub(super) const ROUTER_MAX_TOKENS: usize = limit(option_env!("WZ_LIMIT_ROUTER_MAX_TOKENS"), 64);
pub(super) const ROUTER_MAX_INTERESTS: usize =
    limit(option_env!("WZ_LIMIT_ROUTER_MAX_INTERESTS"), 64);
pub(super) const RX_POOL_BUFFERS: usize =
    limit(option_env!("WZ_LIMIT_RX_POOL_BUFFERS"), no_os_or(2, 1000));
pub(super) const REASSEMBLY_CHAINS: usize = limit(option_env!("WZ_LIMIT_REASSEMBLY_CHAINS"), 3);
pub(super) const SESSION_MAX_PEER_KEYEXPR_ALIASES: usize = limit(
    option_env!("WZ_LIMIT_SESSION_MAX_PEER_KEYEXPR_ALIASES"),
    no_os_or(16016, 65535),
);
pub(super) const SESSION_MAX_REMOTE_DECLS: usize = limit(
    option_env!("WZ_LIMIT_SESSION_MAX_REMOTE_DECLS"),
    no_os_or(17040, 65535),
);
pub(super) const SESSION_MAX_INBOUND_SUB_INTERESTS: usize = limit(
    option_env!("WZ_LIMIT_SESSION_MAX_INBOUND_SUB_INTERESTS"),
    no_os_or(16016, 65535),
);
pub(super) const QUERIER_MAX_PENDING_QUERIES: usize =
    limit(option_env!("WZ_LIMIT_QUERIER_MAX_PENDING_QUERIES"), 0);
pub(super) const WAIT_BEFORE_DROP_US: usize = limit(
    option_env!("WZ_LIMIT_WAIT_BEFORE_DROP_US"),
    pico_or(100000, 1000),
);
pub(super) const WAIT_BEFORE_CLOSE_US: usize =
    limit(option_env!("WZ_LIMIT_WAIT_BEFORE_CLOSE_US"), 5000000);
pub(super) const TX_NO_PROGRESS_WINDOW_US: usize =
    limit(option_env!("WZ_LIMIT_TX_NO_PROGRESS_WINDOW_US"), 5000000);
#[cfg(feature = "tx-expiry-run")]
pub(super) const TX_EXPIRY_CLOSE_AFTER: usize =
    limit(option_env!("WZ_LIMIT_TX_EXPIRY_CLOSE_AFTER"), 0);
// Only a build with tx-expiry-run has it: one without it states none.
#[cfg(not(feature = "tx-expiry-run"))]
const _: () = assert!(
    option_env!("WZ_LIMIT_TX_EXPIRY_CLOSE_AFTER").is_none(),
    "TX_EXPIRY_CLOSE_AFTER is stated for a build without tx-expiry-run, which has no such limit"
);
#[cfg(feature = "reader-never-waits")]
pub(super) const LINK_TX_NO_PROGRESS_MS: usize =
    limit(option_env!("WZ_LIMIT_LINK_TX_NO_PROGRESS_MS"), 0);
// Only a build with reader-never-waits has it: one without it states none.
#[cfg(not(feature = "reader-never-waits"))]
const _: () = assert!(
    option_env!("WZ_LIMIT_LINK_TX_NO_PROGRESS_MS").is_none(),
    "LINK_TX_NO_PROGRESS_MS is stated for a build without reader-never-waits, which has no such limit"
);
pub(super) const DATAGRAM_FRAGMENT_BURST: usize =
    limit(option_env!("WZ_LIMIT_DATAGRAM_FRAGMENT_BURST"), 0);
pub(super) const DATAGRAM_FRAGMENT_GAP_US: usize =
    limit(option_env!("WZ_LIMIT_DATAGRAM_FRAGMENT_GAP_US"), 0);
pub(super) const LINK_CLOSE_LINGER_US: usize =
    limit(option_env!("WZ_LIMIT_LINK_CLOSE_LINGER_US"), 10000000);
pub(super) const QUERY_PARAMETERS_MAX_BYTES: usize =
    limit(option_env!("WZ_LIMIT_QUERY_PARAMETERS_MAX_BYTES"), 0);
pub(super) const QUERY_ATTACHMENT_MAX_BYTES: usize =
    limit(option_env!("WZ_LIMIT_QUERY_ATTACHMENT_MAX_BYTES"), 0);
pub(super) const HANDSHAKE_COOKIE_BYTES: usize =
    limit(option_env!("WZ_LIMIT_HANDSHAKE_COOKIE_BYTES"), 176);
pub(super) const PICO_TX_QUEUE_SIZE: usize = limit(option_env!("WZ_LIMIT_PICO_TX_QUEUE_SIZE"), 8);
pub(super) const SNAPSHOT_PERIOD_MS: usize =
    limit(option_env!("WZ_LIMIT_SNAPSHOT_PERIOD_MS"), 1000);
pub(super) const SNAPSHOT_HISTOGRAM_BUCKETS: usize =
    limit(option_env!("WZ_LIMIT_SNAPSHOT_HISTOGRAM_BUCKETS"), 24);
pub(super) const SUPERVISION_CHECKPOINTS: usize =
    limit(option_env!("WZ_LIMIT_SUPERVISION_CHECKPOINTS"), 4);
pub(super) const E2E_SUPERVISED_STREAMS: usize =
    limit(option_env!("WZ_LIMIT_E2E_SUPERVISED_STREAMS"), 32);
const APP_LINK_QUEUE_BYTES_UNSTATED: usize = {
    let value = pico_or(2050, 262144);
    let value = raised(value, PICO_UNICAST_BATCH_BYTES, 1, 2);
    raised(value, PICO_MULTICAST_BATCH_BYTES, 1, 2)
};
pub(super) const APP_LINK_QUEUE_BYTES: usize = limit(
    option_env!("WZ_LIMIT_APP_LINK_QUEUE_BYTES"),
    APP_LINK_QUEUE_BYTES_UNSTATED,
);
// At least the widest of PICO_UNICAST_BATCH_BYTES and PICO_MULTICAST_BATCH_BYTES, plus 2.
const _: () = assert!(
    APP_LINK_QUEUE_BYTES >= PICO_UNICAST_BATCH_BYTES.saturating_add(2),
    "APP_LINK_QUEUE_BYTES is stated under PICO_UNICAST_BATCH_BYTES plus 2, the least it holds"
);
const _: () = assert!(
    APP_LINK_QUEUE_BYTES >= PICO_MULTICAST_BATCH_BYTES.saturating_add(2),
    "APP_LINK_QUEUE_BYTES is stated under PICO_MULTICAST_BATCH_BYTES plus 2, the least it holds"
);
#[cfg(feature = "serialize-quota")]
pub(super) const SERIALIZE_QUOTA_BYTES: usize =
    limit(option_env!("WZ_LIMIT_SERIALIZE_QUOTA_BYTES"), 0);
// Only a build with serialize-quota has it: one without it states none.
#[cfg(not(feature = "serialize-quota"))]
const _: () = assert!(
    option_env!("WZ_LIMIT_SERIALIZE_QUOTA_BYTES").is_none(),
    "SERIALIZE_QUOTA_BYTES is stated for a build without serialize-quota, which has no such limit"
);
#[cfg(feature = "event-ring")]
pub(super) const EVENT_RING_SLOTS: usize = limit(option_env!("WZ_LIMIT_EVENT_RING_SLOTS"), 64);
// Only a build with event-ring has it: one without it states none.
#[cfg(not(feature = "event-ring"))]
const _: () = assert!(
    option_env!("WZ_LIMIT_EVENT_RING_SLOTS").is_none(),
    "EVENT_RING_SLOTS is stated for a build without event-ring, which has no such limit"
);
pub(super) const EVENT_RECORD_ARGS: usize = limit(option_env!("WZ_LIMIT_EVENT_RECORD_ARGS"), 4);
pub(super) const LOG_RECORDS_HELD: usize = limit(option_env!("WZ_LIMIT_LOG_RECORDS_HELD"), 32);
pub(super) const LOG_MESSAGE_BYTES: usize = limit(option_env!("WZ_LIMIT_LOG_MESSAGE_BYTES"), 256);
#[cfg(feature = "clock-source")]
pub(super) const CLOCK_SOURCES: usize = limit(option_env!("WZ_LIMIT_CLOCK_SOURCES"), 1);
// Only a build with clock-source has it: one without it states none.
#[cfg(not(feature = "clock-source"))]
const _: () = assert!(
    option_env!("WZ_LIMIT_CLOCK_SOURCES").is_none(),
    "CLOCK_SOURCES is stated for a build without clock-source, which has no such limit"
);
pub(super) const E2E_SENDER_SLOTS: usize = limit(option_env!("WZ_LIMIT_E2E_SENDER_SLOTS"), 8);
// Read by e2e-sender-demux alone: a build without it states no value but the default.
#[cfg(not(feature = "e2e-sender-demux"))]
const _: () = assert!(
    E2E_SENDER_SLOTS == 8,
    "E2E_SENDER_SLOTS is stated for a build without e2e-sender-demux, which reads it nowhere"
);
pub(super) const REPLAY_DEPTH_MAX: usize = limit(option_env!("WZ_LIMIT_REPLAY_DEPTH_MAX"), 32);
pub(super) const MESSAGE_CATALOG_ENTRIES: usize =
    limit(option_env!("WZ_LIMIT_MESSAGE_CATALOG_ENTRIES"), 64);
pub(super) const CATALOG_REPLAY_DEPTH_MAX: usize =
    limit(option_env!("WZ_LIMIT_CATALOG_REPLAY_DEPTH_MAX"), 32);
pub(super) const INSTANCE_KEY_FIELDS: usize = limit(option_env!("WZ_LIMIT_INSTANCE_KEY_FIELDS"), 2);
// Read by instance-key alone: a build without it states no value but the default.
#[cfg(not(feature = "instance-key"))]
const _: () = assert!(
    INSTANCE_KEY_FIELDS == 2,
    "INSTANCE_KEY_FIELDS is stated for a build without instance-key, which reads it nowhere"
);
pub(super) const INSTANCES_PER_MESSAGE: usize =
    limit(option_env!("WZ_LIMIT_INSTANCES_PER_MESSAGE"), 32);
// Read by instance-key alone: a build without it states no value but the default.
#[cfg(not(feature = "instance-key"))]
const _: () = assert!(
    INSTANCES_PER_MESSAGE == 32,
    "INSTANCES_PER_MESSAGE is stated for a build without instance-key, which reads it nowhere"
);
pub(super) const CLOCK_MAX_FORWARD_STEP_MS: usize =
    limit(option_env!("WZ_LIMIT_CLOCK_MAX_FORWARD_STEP_MS"), 500);
pub(super) const DECLARATION_SYNC_BURST_MESSAGES: usize =
    limit(option_env!("WZ_LIMIT_DECLARATION_SYNC_BURST_MESSAGES"), 8);
// A session core built with `limits-zenoh` (the zenoh-c ABI's `os-host`) takes zenoh's own
// `routing/interests/timeout`. Cargo unifies the core's features over one graph: a graph that
// holds the pico ABI beside the zenoh-c ABI's `os-host` builds the pico ABI at that value too.
pub(super) const DECLARATION_SYNC_FINAL_TIMEOUT_MS: usize = limit(
    option_env!("WZ_LIMIT_DECLARATION_SYNC_FINAL_TIMEOUT_MS"),
    zenoh_or(10000, 1000),
);
pub(super) const DECLARATION_SYNC_INTERVAL_MS: usize =
    limit(option_env!("WZ_LIMIT_DECLARATION_SYNC_INTERVAL_MS"), 1);
pub(super) const DECLARATION_SYNC_RX_NO_PROGRESS_MS: usize = limit(
    option_env!("WZ_LIMIT_DECLARATION_SYNC_RX_NO_PROGRESS_MS"),
    0,
);
// Read by declaration-sync-watch alone: a build without it states no value but the default.
#[cfg(not(feature = "declaration-sync-watch"))]
const _: () = assert!(
    DECLARATION_SYNC_RX_NO_PROGRESS_MS == 0,
    "DECLARATION_SYNC_RX_NO_PROGRESS_MS is stated for a build without declaration-sync-watch, which reads it nowhere"
);
pub(super) const DECLARATION_SYNC_RETRY_INTERVAL_MS: usize = limit(
    option_env!("WZ_LIMIT_DECLARATION_SYNC_RETRY_INTERVAL_MS"),
    0,
);
pub(super) const DECLARATION_SYNC_TX_NO_PROGRESS_MS: usize = limit(
    option_env!("WZ_LIMIT_DECLARATION_SYNC_TX_NO_PROGRESS_MS"),
    0,
);
pub(super) const HANDED_LEG_BYTES: usize = limit(option_env!("WZ_LIMIT_HANDED_LEG_BYTES"), 4096);
pub(super) const UDP_PORT_SLOTS: usize =
    limit(option_env!("WZ_LIMIT_UDP_PORT_SLOTS"), pico_or(10, 64));
// A session core built with `limits-zenoh` (the zenoh-c ABI's `os-host`) takes zenoh's own
// `transport/link/tx/batch_size`. Cargo unifies the core's features over one graph: a graph that
// holds the pico ABI beside the zenoh-c ABI's `os-host` builds the pico ABI at that value too.
pub(super) const PICO_UNICAST_BATCH_BYTES: usize = limit(
    option_env!("WZ_LIMIT_PICO_UNICAST_BATCH_BYTES"),
    zenoh_or(65535, 2048),
);
pub(super) const PICO_MULTICAST_BATCH_BYTES: usize =
    limit(option_env!("WZ_LIMIT_PICO_MULTICAST_BATCH_BYTES"), 2048);
pub(super) const PICO_LEASE_MS: usize = limit(option_env!("WZ_LIMIT_PICO_LEASE_MS"), 10000);
pub(super) const PICO_SOCKET_TIMEOUT_MS: usize =
    limit(option_env!("WZ_LIMIT_PICO_SOCKET_TIMEOUT_MS"), 100);
pub(super) const PICO_CONNECT_TIMEOUT_MS: usize =
    limit(option_env!("WZ_LIMIT_PICO_CONNECT_TIMEOUT_MS"), 10000);
pub(super) const RECONNECT_INTERVAL_MS: usize =
    limit(option_env!("WZ_LIMIT_RECONNECT_INTERVAL_MS"), 1000);
pub(super) const RECONNECT_ATTEMPT_TIMEOUT_MS: usize =
    limit(option_env!("WZ_LIMIT_RECONNECT_ATTEMPT_TIMEOUT_MS"), 0);
pub(super) const MULTICAST_REOPEN_INTERVAL_MS: usize =
    limit(option_env!("WZ_LIMIT_MULTICAST_REOPEN_INTERVAL_MS"), 1000);
pub(super) const PICO_FRAG_MAX_BYTES: usize =
    limit(option_env!("WZ_LIMIT_PICO_FRAG_MAX_BYTES"), 4096);
pub(super) const PICO_ACCEPT_TIMEOUT_MS: usize =
    limit(option_env!("WZ_LIMIT_PICO_ACCEPT_TIMEOUT_MS"), 1000);
pub(super) const PICO_KEEPALIVES_PER_LEASE: usize =
    limit(option_env!("WZ_LIMIT_PICO_KEEPALIVES_PER_LEASE"), 3);
pub(super) const QUIC_SENT_ROWS: usize = limit(option_env!("WZ_LIMIT_QUIC_SENT_ROWS"), 16);
pub(super) const QUIC_RANGE_ROWS: usize = limit(option_env!("WZ_LIMIT_QUIC_RANGE_ROWS"), 4);
pub(super) const QUIC_SEND_RING_BYTES: usize =
    limit(option_env!("WZ_LIMIT_QUIC_SEND_RING_BYTES"), 2920);
pub(super) const QUIC_RECEIVE_RING_BYTES: usize =
    limit(option_env!("WZ_LIMIT_QUIC_RECEIVE_RING_BYTES"), 3072);
