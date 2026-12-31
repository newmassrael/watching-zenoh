//
// Copyright (c) 2022 ZettaScale Technology
//
// This program and the accompanying materials are made available under the
// terms of the Eclipse Public License 2.0 which is available at
// http://www.eclipse.org/legal/epl-2.0, or the Apache License, Version 2.0
// which is available at https://www.apache.org/licenses/LICENSE-2.0.
//
// SPDX-License-Identifier: EPL-2.0 OR Apache-2.0
//
// Contributors:
//   ZettaScale Zenoh Team, <zenoh@zettascale.tech>
//

#ifndef INCLUDE_ZENOH_PICO_CONFIG_H
#define INCLUDE_ZENOH_PICO_CONFIG_H

/* #undef ZP_SYSTEM_PLATFORM_HEADER */

#ifdef ZENOH_GENERIC
#include <zenoh_generic_config.h>
#else

/*--- CMake generated config; pass values to CMake to change the following tokens ---*/
#define Z_FRAG_MAX_SIZE 4096
#define Z_BATCH_UNICAST_SIZE 2048
#define Z_BATCH_MULTICAST_SIZE 2048
#define Z_CONFIG_SOCKET_TIMEOUT 100
#define Z_TRANSPORT_LEASE 10000
#define Z_TRANSPORT_LEASE_EXPIRE_FACTOR 3
#define Z_RUNTIME_MAX_TASKS 64
#define Z_RUNTIME_IDLE_READ_TASK_SLEEP 0
#define Z_TRANSPORT_ACCEPT_TIMEOUT 1000
#define Z_TRANSPORT_CONNECT_TIMEOUT 10000

/* #undef Z_FEATURE_UNSTABLE_API */
#define Z_FEATURE_CONNECTIVITY 0
#define Z_FEATURE_MULTI_THREAD 1
#define Z_FEATURE_PUBLICATION 1
#define Z_FEATURE_ADVANCED_PUBLICATION 0
#define Z_FEATURE_SUBSCRIPTION 1
#define Z_FEATURE_ADVANCED_SUBSCRIPTION 0
#define Z_FEATURE_QUERY 0
#define Z_FEATURE_QUERYABLE 0
#define Z_FEATURE_LIVELINESS 0
#define Z_FEATURE_RAWETH_TRANSPORT 0
#define Z_FEATURE_INTEREST 1
#define Z_FEATURE_LINK_TCP 0
#define Z_FEATURE_LINK_BLUETOOTH 0
#define Z_FEATURE_LINK_WS 0
#define Z_FEATURE_LINK_SERIAL 0
#define Z_FEATURE_LINK_SERIAL_USB 0
#define Z_FEATURE_LINK_TLS 0
#define Z_FEATURE_SCOUTING 1
#define Z_FEATURE_LINK_UDP_MULTICAST 0
#define Z_FEATURE_LINK_UDP_UNICAST 1
#define Z_FEATURE_MULTICAST_TRANSPORT 0
#define Z_FEATURE_UNICAST_TRANSPORT 1
#define Z_FEATURE_FRAGMENTATION 1
#define Z_FEATURE_ENCODING_VALUES 1
#define Z_FEATURE_TCP_NODELAY 1
#define Z_FEATURE_LOCAL_SUBSCRIBER 0
#define Z_FEATURE_LOCAL_QUERYABLE 0
#define Z_FEATURE_SESSION_CHECK 1
#define Z_FEATURE_BATCHING 1
#define Z_FEATURE_BATCH_TX_MUTEX 0
#define Z_FEATURE_BATCH_PEER_MUTEX 0
#define Z_FEATURE_MATCHING 1
#define Z_FEATURE_RX_CACHE 0
#define Z_FEATURE_UNICAST_PEER 1
#define Z_FEATURE_AUTO_RECONNECT 1
#define Z_FEATURE_MULTICAST_DECLARATIONS 0
#define Z_FEATURE_ADMIN_SPACE 0

// End of CMake generation

#endif /* ZENOH_GENERIC */

/*------------------ Runtime configuration properties ------------------*/
/**
 * The library mode.
 * Accepted values : `"client"`, `"peer"`.
 * Default value : `"client"`.
 */
#define Z_CONFIG_MODE_KEY 0x40
#define Z_CONFIG_MODE_CLIENT "client"
#define Z_CONFIG_MODE_PEER "peer"
#define Z_CONFIG_MODE_DEFAULT Z_CONFIG_MODE_CLIENT

/**
 * The locator of a peer to connect to.
 * Accepted values : `<locator>` (ex: `"tcp/10.10.10.10:7447"`).
 * Default value : None.
 * Multiple values are accepted in peer to peer unicast mode.
 */
#define Z_CONFIG_CONNECT_KEY 0x41

/**
 * A locator to listen on.
 * Accepted values : `<locator>` (ex: `"tcp/10.10.10.10:7447"`).
 * Default value : None.
 * Multiple values are not accepted in zenoh-pico.
 */
#define Z_CONFIG_LISTEN_KEY 0x42

/**
 * The user name to use for authentication.
 * Accepted values : `<string>`.
 * Default value : None.
 */
#define Z_CONFIG_USER_KEY 0x43

/**
 * The password to use for authentication.
 * Accepted values : `<string>`.
 * Default value : None.
 */
#define Z_CONFIG_PASSWORD_KEY 0x44

/**
 * Activates/Deactivates multicast scouting.
 * Accepted values : `false`, `true`.
 * Default value : `true`.
 */
#define Z_CONFIG_MULTICAST_SCOUTING_KEY 0x45
#define Z_CONFIG_MULTICAST_SCOUTING_DEFAULT "true"

/**
 * The multicast address and ports to use for multicast scouting.
 * Accepted values : `<ip address>:<port>`.
 * Default value : `"224.0.0.224:7446"`.
 */
#define Z_CONFIG_MULTICAST_LOCATOR_KEY 0x46
#define Z_CONFIG_MULTICAST_LOCATOR_DEFAULT "udp/224.0.0.224:7446"

/**
 * In client mode, the period dedicated to scouting a router before failing.
 * Accepted values : `<int in milliseconds>`.
 * Default value : `"1000"`.
 */
#define Z_CONFIG_SCOUTING_TIMEOUT_KEY 0x47
#define Z_CONFIG_SCOUTING_TIMEOUT_DEFAULT "1000"

/**
 * The entities to find in the multicast scouting, defined as a bitwise value.
 * Accepted values : [0-7]. Bitwise value are defined in :c:enum:`z_whatami_t`.
 * Default value : `3`.
 */
#define Z_CONFIG_SCOUTING_WHAT_KEY 0x48
#define Z_CONFIG_SCOUTING_WHAT_DEFAULT "3"

/**
 * A configurable and static Zenoh ID to be used on Zenoh Sessions.
 * Accepted values : `<UUDI 128-bit>`.
 */
#define Z_CONFIG_SESSION_ZID_KEY 0x49

/**
 * Indicates if data messages should be timestamped.
 * Accepted values : `false`, `true`.
 * Default value : `false`.
 */
#define Z_CONFIG_ADD_TIMESTAMP_KEY 0x4A
#define Z_CONFIG_ADD_TIMESTAMP_DEFAULT "false"

/*------------------ TLS configuration properties ------------------*/
#define Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY 0x4B
#define Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY 0x4C
#define Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_KEY 0x4D
#define Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_BASE64_KEY 0x4E
#define Z_CONFIG_TLS_LISTEN_CERTIFICATE_KEY 0x4F
#define Z_CONFIG_TLS_LISTEN_CERTIFICATE_BASE64_KEY 0x50
#define Z_CONFIG_TLS_ENABLE_MTLS_KEY 0x51
#define Z_CONFIG_TLS_CONNECT_PRIVATE_KEY_KEY 0x52
#define Z_CONFIG_TLS_CONNECT_PRIVATE_KEY_BASE64_KEY 0x53
#define Z_CONFIG_TLS_CONNECT_CERTIFICATE_KEY 0x54
#define Z_CONFIG_TLS_CONNECT_CERTIFICATE_BASE64_KEY 0x55
#define Z_CONFIG_TLS_VERIFY_NAME_ON_CONNECT_KEY 0x56

/*------------------ Connect behaviour properties ------------------*/

#ifdef Z_FEATURE_UNSTABLE_API
/**
 * The timeout dedicated to establishing connections to configured
 * connect locators.
 *
 * Accepted values : `<int in milliseconds>`.
 * - `0`  : no retry, try each locator once
 * - `>0` : retry retryable locators until timeout expires
 * - `-1` : retry indefinitely until a connection is established
 *
 * A locator that does not answer is waited for up to the time stated, so an
 * open of n locators waits at most n times it, and one that refuses at once
 * takes none of it.
 *
 * In client mode, this applies to the initial connection attempt and
 * requires at least one locator to succeed.
 *
 * In peer mode, this applies to the initial connection phase for
 * configured locators.
 *
 * Default value : `"0"`.
 *
 * .. warning:: This API has been marked as unstable: it works as advertised, but it may be changed in a future release.
 */
#define Z_CONFIG_CONNECT_TIMEOUT_KEY 0x57
#endif
#define Z_CONFIG_CONNECT_TIMEOUT_DEFAULT "0"

#ifdef Z_FEATURE_UNSTABLE_API
/**
 * Indicates whether the application should fail if connection attempts
 * to configured connect locators do not succeed.
 *
 * Accepted values : `false`, `true`.
 * - `true`  : fail if the connection phase does not establish the required connectivity
 * - `false` : allow the session to continue even if some connections fail
 *
 * In client mode, this requires at least one locator to be successfully connected.
 *
 * In peer mode, this controls whether failures while connecting configured
 * peer locators are tolerated. If set to `true`, non-retryable connect errors
 * fail immediately. Retryable connect errors are retried according to
 * `Z_CONFIG_CONNECT_TIMEOUT_KEY`; if the timeout expires before the required
 * connectivity is established, `z_open` fails.
 *
 * Default value : `"true"` in client mode, `"false"` in peer mode.
 *
 * .. warning:: This API has been marked as unstable: it works as advertised, but it may be changed in a future release.
 */
#define Z_CONFIG_CONNECT_EXIT_ON_FAILURE_KEY 0x58
#endif
#define Z_CONFIG_CONNECT_EXIT_ON_FAILURE_CLIENT_DEFAULT "true"
#define Z_CONFIG_CONNECT_EXIT_ON_FAILURE_PEER_DEFAULT "false"

/*------------------ Listen behaviour properties ------------------*/

#ifdef Z_FEATURE_UNSTABLE_API
/**
 * The timeout dedicated to opening configured listen locators.
 *
 * Accepted values : `<int in milliseconds>`.
 * - `0`  : no retry, try each locator once
 * - `>0` : retry retryable locators until timeout expires
 * - `-1` : retry indefinitely until a listener is established
 *
 * In peer mode, this applies to the initial listen phase for
 * configured locators.
 *
 * Default value : `"0"`.
 *
 * .. warning:: This API has been marked as unstable: it works as advertised, but it may be changed in a future release.
 */
#define Z_CONFIG_LISTEN_TIMEOUT_KEY 0x59
#endif
#define Z_CONFIG_LISTEN_TIMEOUT_DEFAULT "0"

#ifdef Z_FEATURE_UNSTABLE_API
/**
 * Indicates whether the application should fail if configured listen
 * locators cannot be opened.
 *
 * Accepted values : `false`, `true`.
 * - `true`  : fail if the listen phase does not establish the required listeners
 * - `false` : allow the session to continue even if listen attempts fail
 *
 * In peer mode, this applies to the initial listen phase for
 * configured locators.
 * If set to `true`, non-retryable listen errors fail immediately.
 * Retryable listen errors are retried according to
 * `Z_CONFIG_LISTEN_TIMEOUT_KEY`; if the timeout expires before the
 * listen locator is opened, `z_open` fails.
 *
 * Default value : `"true"`.
 *
 * .. warning:: This API has been marked as unstable: it works as advertised, but it may be changed in a future release.
 */
#define Z_CONFIG_LISTEN_EXIT_ON_FAILURE_KEY 0x5A
#endif
#define Z_CONFIG_LISTEN_EXIT_ON_FAILURE_DEFAULT "true"

/*------------------ Compile-time configuration properties ------------------*/
/**
 * Default length for Zenoh ID. Maximum size is 16 bytes.
 * This configuration will only be applied to Zenoh IDs generated by Zenoh-Pico.
 */
#define Z_ZID_LENGTH 16

/**
 * Protocol version identifier.
 * Do not change this value.
 */
#define Z_PROTO_VERSION 0x09

/**
 * Default multicast session join interval in milliseconds.
 */
#define Z_JOIN_INTERVAL 2500

#define Z_SN_RESOLUTION 0x02
#define Z_REQ_RESOLUTION 0x02

/**
 * Default size for the rx cache size (if activated).
 */
#define Z_RX_CACHE_SIZE 10

/**
 * Default get timeout in milliseconds.
 */
#define Z_GET_TIMEOUT_DEFAULT 10000

/**
 * Maximum number of connections for unicast listen sockets.
 */
#define Z_LISTEN_MAX_CONNECTION_NB 10

/**
 * Maximum number of network interfaces to use for multicast scouting.
 */
#if Z_FEATURE_SCOUTING == 1
#define Z_MAX_NUM_SCOUT_INTERFACES 10
#else
#define Z_MAX_NUM_SCOUT_INTERFACES 0
#endif

/**
 * Default "nop" instruction
 */
#define ZP_ASM_NOP __asm__("nop")

/* The capabilities of this library that no Z_FEATURE_* switch states, each 1
 * when this build has it, as the build's conformance statement states them. */
/* zenoh-pico's port for linux-x86_64-glibc has not Z_FEATURE_LINK_WS: each is 0 above,
 * and a capability of this library one of them names is stated here. */
/* Z_FEATURE_LINK_TLS declare zenoh-pico's own implementation of a plane this
 * library carries as its own: each is 0 above, and the capability it names is
 * stated here. */
#define ZEXT_FEATURE_MULTICAST_DECLARATIONS 0
#define ZEXT_FEATURE_ADVANCED_LENT_STORAGE 0
#define ZEXT_FEATURE_ADVANCED_SOURCE_RETENTION 0
#define ZEXT_FEATURE_LINK_HISTORY_GATE 0
#define ZEXT_FEATURE_ADVANCED_NODE_CLOCK 0
#define ZEXT_FEATURE_ADVANCED_TIME_GRAMMAR 0
#define ZEXT_FEATURE_ADVANCED_NUMBER_AFTER_TIME 0
#define ZEXT_FEATURE_ADVANCED_PERIODIC_AT_DECLARE 0
#define ZEXT_FEATURE_SCOUT_GROUP_SOCKET 0
#define ZEXT_FEATURE_SCOUT_RX_VERDICTS 0
#define ZEXT_FEATURE_ZENOH_SESSION_RULES 0
#define ZEXT_FEATURE_CLOCK_SOURCE 0
#define ZEXT_FEATURE_EVENT_RING 0
#define ZEXT_FEATURE_SUPERVISION 0
#define ZEXT_FEATURE_RESOURCE_SNAPSHOT 0
#define ZEXT_FEATURE_SESSION_MEMORY 0
#define ZEXT_FEATURE_COMMIT_ROWS 0
#define ZEXT_FEATURE_PANIC_REPORT_FORMATTED 0
#define ZEXT_FEATURE_DECLARATIONS_SYNCED_EVENT 0
#define ZEXT_FEATURE_REMOTE_DECLARATION_WATCH 0
#define ZEXT_FEATURE_GOSSIP 0
#define ZEXT_FEATURE_LINK_EVENT_CAUSE 0
#define ZEXT_FEATURE_CALL_CAUSE 0
#define ZEXT_FEATURE_LOG_SINK 0
#define ZEXT_FEATURE_LINK_FACTS 0
#define ZEXT_FEATURE_SESSION_COUNTS 0
#define ZEXT_FEATURE_SEND_WAIT 0
#define ZEXT_FEATURE_SESSION_STATE 0
#define ZEXT_FEATURE_LINK_LOSS_DETAIL 0
#define ZEXT_FEATURE_LINK_ACCESSORS 0
#define ZEXT_FEATURE_LOCAL_SUBSCRIBER 0
#define ZEXT_FEATURE_LOCAL_QUERYABLE 0
#define ZEXT_FEATURE_RECONNECT_PACE 0
#define ZEXT_FEATURE_KEEP_ALIVE_AFTER_SEND 0
#define ZEXT_FEATURE_PEER_CLOSE_FINAL 0
#define ZEXT_FEATURE_SESSION_STEP 0
#define ZEXT_FEATURE_CONFIG_DRIVE 0
#define ZEXT_FEATURE_REDECLARE 0
#define ZEXT_FEATURE_TESTING_DOORS 0
#define ZEXT_FEATURE_TRANSMIT_HOLD 0
#define ZEXT_FEATURE_OPEN_DECLARED 0
#define ZEXT_FEATURE_OPEN_TABLE 0
#define ZEXT_FEATURE_OPEN_TABLE_TOOL 0
#define ZEXT_FEATURE_CLOSE_KEEP_CLOSING 0
#define ZEXT_FEATURE_LINK_PEER 0
#define ZEXT_FEATURE_QUERY_REQUEST_ID 0
#define ZEXT_FEATURE_ENTITY_SETTINGS 0
#define ZEXT_FEATURE_GET_TO_PEER 0
#define ZEXT_FEATURE_GET_OPTIONS 0
#define ZEXT_FEATURE_LINK_REPORT 0
#define ZEXT_FEATURE_CALLBACKS_REFUSED 0
#define ZEXT_FEATURE_THREAD_NAMES 0
#define ZEXT_FEATURE_LEASE_BESIDE_READ 0
#define ZEXT_FEATURE_LOCALITY_CHECK 0
#define ZEXT_FEATURE_ENCODING_PARTS 0
#define ZEXT_FEATURE_PUBLICATION_OPTIONS 0
#define ZEXT_FEATURE_PUBLICATION_TARGETS 0
#define ZEXT_FEATURE_PUBLICATION_FALLBACK 0
#define ZEXT_FEATURE_PUBLICATION_REACHED_TARGETS 0
#define ZEXT_FEATURE_PUBLISHER_SETTINGS 0
#define ZEXT_FEATURE_PUBLISHER_METADATA 0
#define ZEXT_FEATURE_LINK_TLS 0
#define ZEXT_FEATURE_TLS_MBEDTLS 0
#define ZEXT_FEATURE_LINK_TLS_PSK 0
#define ZEXT_FEATURE_LINK_TLS_PSK_LEGACY_SUITE 0
#define ZEXT_FEATURE_LINK_DTLS 0
#define ZEXT_FEATURE_TLS_MATERIAL_AT_LINK 0
#define ZEXT_FEATURE_TLS_EMPTY_ROOTS_REFUSED 0
#define ZEXT_FEATURE_E2E_SENDER 0
#define ZEXT_FEATURE_E2E_RECEIVER 0
#define ZEXT_FEATURE_E2E_SENDER_DEMUX 0
#define ZEXT_FEATURE_E2E_CELL_EXPECT 0
#define ZEXT_FEATURE_INSTANCE_KEY 0
#define ZEXT_FEATURE_SERIALIZE_QUOTA 0
#define ZEXT_FEATURE_SEGMENT_SENDER 0
#define ZEXT_FEATURE_TRANSFER_RECEIVER 0
#define ZEXT_FEATURE_TRANSFER_SENDER 0
#define ZEXT_FEATURE_TRANSFER_ENDPOINT 0
#define ZEXT_FEATURE_E2E_SUPERVISION 0
#define ZEXT_FEATURE_REPLAY_CACHE 0
#define ZEXT_FEATURE_MESSAGE_CATALOG 0
#define ZEXT_FEATURE_MESSAGE_PAYLOAD 0
#define ZEXT_FEATURE_PROTO_TEXT 0
#define ZEXT_FEATURE_APP_TRANSPORT 0
#define ZEXT_FEATURE_APP_TRANSPORT_LEND 0
#define ZEXT_FEATURE_TIME_BASE 0
#define ZEXT_FEATURE_ENTROPY_SOURCE 0
#define ZEXT_FEATURE_OBJECT_POOL 0
#define ZEXT_FEATURE_OBJECT_POOL_REGION 0
#define ZEXT_FEATURE_MEMORY_PROVIDER 0
#define ZEXT_FEATURE_PLACED_CHANNELS 0
#define ZEXT_FEATURE_SCOUT_STORAGE 0
#define ZEXT_FEATURE_CONFIG_PLAN 0
#define ZEXT_FEATURE_KEY_WIRE_FORMS 0
#define ZEXT_FEATURE_KEYEXPR_DECLARE_ON_USE 0
#define ZEXT_FEATURE_KEYEXPR_DECLARE_ON_INTEREST 0
#define ZEXT_FEATURE_DECLARATION_SYNC_LOSE_LINK 0
#define ZEXT_FEATURE_SHARED_KEY_IDS 0
#define ZEXT_FEATURE_STATIC_KEY_IDS 0
#define ZEXT_FEATURE_LINK_SETTINGS 0
#define ZEXT_FEATURE_LINK_TIMES 0
#define ZEXT_FEATURE_LINK_TASKS 0
#define ZEXT_FEATURE_LINK_DISPATCH 0
#define ZEXT_FEATURE_LINK_WRITE_FILTER 0
#define ZEXT_FEATURE_LINK_CAPACITY 0
#define ZEXT_FEATURE_TASK_ATTRIBUTES 0
#define ZEXT_FEATURE_TASK_DEADLINES 0
#define ZEXT_FEATURE_SWITCH_DOORS 0
#define ZEXT_FEATURE_PUBLISH_RETRY 0
#define ZEXT_FEATURE_KEYEXPR_ON_LINKS 0
#define ZEXT_FEATURE_MATCHING_LINKS 0
#define ZEXT_FEATURE_LINK_SET_READS 0
#define ZEXT_FEATURE_ENTITY_LINK_TABLE 0
#define ZEXT_FEATURE_NAMED_LINK_SETS 0
#define ZEXT_FEATURE_ENTITY_LINK_RULES 0
#define ZEXT_FEATURE_PEER_SLOTS 0
#define ZEXT_FEATURE_TOKEN_STATE 0
#define ZEXT_FEATURE_KEY_SET_CLOSED 0
#define ZEXT_FEATURE_CONFIG_POLICY 0
#define ZEXT_FEATURE_CONFORMANCE_DIGEST 0
#define ZEXT_FEATURE_CAPABILITY_QUERY 0
#define ZEXT_FEATURE_CONFIG_DOCUMENT 0
#define ZEXT_FEATURE_CONFIG_E2E 0
#define ZEXT_FEATURE_DEVICE_REQUIRES 0
#define ZEXT_FEATURE_TX_EXPIRY_RUN 0
#define ZEXT_FEATURE_TX_FRAGMENT_CREDIT 0
#define ZEXT_FEATURE_TX_HELD_WAIT 0
#define ZEXT_FEATURE_DIAL_ADDRESS_READER 0
#define ZEXT_FEATURE_LISTEN_IN_BACKGROUND 0
#define ZEXT_FEATURE_ACCEPT_PENDING_CLOSE 0
#define ZEXT_FEATURE_LISTEN_SET 0
#define ZEXT_FEATURE_LINK_TAKEOVER 0
#define ZEXT_FEATURE_CONFIG_LIMITS 0
#define ZEXT_FEATURE_INTEREST_FUTURE 0
#define ZEXT_FEATURE_INTEREST_ANSWER 0
#define ZEXT_FEATURE_MULTICAST_LOCATOR_KEYS 0
#define ZEXT_FEATURE_QUERY_REPLIES_WITH_FINAL 0
#define ZEXT_FEATURE_MULTICAST_SEND_HOLD 0
#define ZEXT_FEATURE_GROUP_TX_COALESCE 0
#define ZEXT_FEATURE_GROUP_RX_BURST 0
#define ZEXT_FEATURE_GROUP_OWN_SOURCE_FILTER 0
#define ZEXT_FEATURE_GROUP_PORT_KEPT 0
#define ZEXT_FEATURE_GROUP_JOIN_RETRY 0
#define ZEXT_FEATURE_GROUP_ANSWER_RESUME 0
#define ZEXT_FEATURE_MULTICAST_LOOPBACK 0
#define ZEXT_FEATURE_MULTICAST_BESIDE_UNICAST 0
#define ZEXT_FEATURE_CONNECT_JOINS_GROUP 0
#define ZEXT_FEATURE_GROUP_LINK_ONCE 0
#define ZEXT_FEATURE_GROUP_KEY_FORM 0
#define ZEXT_FEATURE_GROUP_INTERFACE_AUTO 0
#define ZEXT_FEATURE_GROUP_SHARED_PORT 0
#define ZEXT_FEATURE_SESSION_GROUPS 0
#define ZEXT_FEATURE_UDP_LISTEN 0
#define ZEXT_FEATURE_LINK_ADMISSION 0
#define ZEXT_FEATURE_ACCEPT_COOKIE 0
#define ZEXT_FEATURE_HANDSHAKE_SIEVE 0
#define ZEXT_FEATURE_INTERFACE_LIST_NO_HEAP 0
#define ZEXT_FEATURE_FACE_SEND_PLACES 0
#define ZEXT_FEATURE_READER_NEVER_WAITS 0
#define ZEXT_FEATURE_PREPARED_GROUP_PUTS 0
#define ZEXT_FEATURE_RX_KEY_PLANS 0
#define ZEXT_FEATURE_PUSH_RUNS 0
#define ZEXT_FEATURE_CONCURRENT_READS 0
#define ZEXT_FEATURE_REASSEMBLY_ROUTER 0
#define ZEXT_FEATURE_HANDSHAKE_REGIONS 0
#define ZEXT_FEATURE_CLOSE_TELLS_PEERS 0
#define ZEXT_FEATURE_DATAGRAM_CLOSE_TAG 0
#define ZEXT_FEATURE_INITIAL_FINAL_EVERY_PEER_LINK 0
#define ZEXT_FEATURE_LEASE_EXPIRY_CLOSE 0
#define ZEXT_FEATURE_EXT_BODY_RULES 0
#define ZEXT_FEATURE_SCOUTING_EXT_READ_PAST 0
#define ZEXT_FEATURE_DECLARATION_REFUSAL_EXCLUDES 0
#define ZEXT_FEATURE_UNHELD_TOKEN_RETRACTION 0
#define ZEXT_FEATURE_DECLARATION_REPEATS_ONCE 0
#define ZEXT_FEATURE_LOST_DECLARATIONS_ASKED 0
#define ZEXT_FEATURE_SOURCED_TOKENS 0
#define ZEXT_FEATURE_UNKNOWN_RETRACTION_COUNT 0

/* The value of each limit in this build. A config can lower one a session reads when the
 * session opens and never raises it, and a limit no config states is this value. A program
 * checks its own counts against them when it compiles:
 * _Static_assert(4 <= ZEXT_LIMIT_MAX_SUBSCRIPTIONS, "four subscribers"). */
#define ZEXT_LIMIT_MAX_KEYEXPR_BYTES 256
#define ZEXT_LIMIT_KEY_ARENA_BYTES 16777216
#define ZEXT_LIMIT_OPEN_COMMITTED_ROWS 4294967295
#define ZEXT_LIMIT_MAX_SUBSCRIPTIONS 100
#define ZEXT_LIMIT_MATCH_MEMO_SLOTS 8
#define ZEXT_LIMIT_MATCH_MEMO_FIXED_SLOTS 0
#define ZEXT_LIMIT_MATCH_MEMO_KEY_BYTES 64
#define ZEXT_LIMIT_DELIVERY_LANE_EVENTS 64
#define ZEXT_LIMIT_DELIVERY_LANE_BYTES 65536
#define ZEXT_LIMIT_DELIVERY_LANE_CALLBACKS 256
#define ZEXT_LIMIT_MAX_QUERYABLES 100
#define ZEXT_LIMIT_LINK_TX_BATCHES 1
#define ZEXT_LIMIT_LINK_RX_BATCHES 1
#define ZEXT_LIMIT_MAX_HISTORY_QUERYABLES 0
#define ZEXT_LIMIT_MAX_PENDING_QUERIES 1024
#define ZEXT_LIMIT_LINK_NOTED_REQUESTS 16
#define ZEXT_LIMIT_MAX_DECL_OBSERVERS 8
#define ZEXT_LIMIT_MAX_LIVELINESS_SUBSCRIPTIONS 100
#define ZEXT_LIMIT_MAX_LOCAL_TOKENS 100
#define ZEXT_LIMIT_MAX_PUBLISHERS 1000
#define ZEXT_LIMIT_MAX_QUERIERS 16
#define ZEXT_LIMIT_MAX_MATCHING_LISTENERS 16
#define ZEXT_LIMIT_MAX_DECL_WATCHES 4
#define ZEXT_LIMIT_PLAN_SLOTS 4
#define ZEXT_LIMIT_MAX_TRANSPORT_EVENTS_LISTENERS 4
#define ZEXT_LIMIT_MAX_LINK_EVENTS_LISTENERS 4
#define ZEXT_LIMIT_MAX_DECLARED_KEYEXPRS 4096
#define ZEXT_LIMIT_HELD_SESSIONS 4
#define ZEXT_LIMIT_ENGINE_ROWS 256
#define ZEXT_LIMIT_HELD_COMMITTED_SLOTS 4294967295
#define ZEXT_LIMIT_HELD_SAMPLES 16384
#define ZEXT_LIMIT_HELD_REPLIES 16384
#define ZEXT_LIMIT_HELD_QUERIES 16384
#define ZEXT_LIMIT_HELD_CONFIGS 8
#define ZEXT_LIMIT_HELD_HELLOS 16
#define ZEXT_LIMIT_HELD_PAYLOAD_BYTES 67108864
#define ZEXT_LIMIT_HELD_ENCODINGS 16
#define ZEXT_LIMIT_MAX_ENCODING_SCHEMA_BYTES 255
#define ZEXT_LIMIT_CONFIG_ENTRIES 32
#define ZEXT_LIMIT_SCOUT_HELLO_LOCATORS 8
#define ZEXT_LIMIT_SCOUT_RECORD_BYTES 2048
#define ZEXT_LIMIT_CONFIG_DOCUMENT_DEPTH 16
#define ZEXT_LIMIT_CONFIG_TEXT_BYTES 16384
#define ZEXT_LIMIT_MAX_INBOUND_SUB_INTERESTS 4096
#define ZEXT_LIMIT_MAX_INBOUND_KEY_INTERESTS 16
#define ZEXT_LIMIT_MAX_PEER_KEYEXPR_ALIASES 65535
#define ZEXT_LIMIT_MAX_SHARED_KEY_IDS 256
#define ZEXT_LIMIT_STATS_KEY_SERIES 8
#define ZEXT_LIMIT_MAX_REMOTE_DECLS 65535
#define ZEXT_LIMIT_MAX_PENDING_REPLIES 1024
#define ZEXT_LIMIT_MAX_PENDING_FINALS 1024
#define ZEXT_LIMIT_MAX_REPLY_PAYLOAD_BYTES 1024
#define ZEXT_LIMIT_MAX_ADMIN_REPLY_BYTES 1024
#define ZEXT_LIMIT_MAX_ADMIN_LOCATORS 4
#define ZEXT_LIMIT_MAX_ADMIN_SESSION_LINKS 2
#define ZEXT_LIMIT_MAX_MULTICAST_REPLIES 8
#define ZEXT_LIMIT_MAX_TASKS 11
#define ZEXT_LIMIT_MAX_TIMERS 16
#define ZEXT_LIMIT_MOST_RECEIVE_OWNERS 16
#define ZEXT_LIMIT_MAX_TICKERS 16
#define ZEXT_LIMIT_MAX_GATED_PUBLISHERS 4
#define ZEXT_LIMIT_MAX_GATED_LINKS 8
#define ZEXT_LIMIT_GROUP_READS_PER_MOVE 16
#define ZEXT_LIMIT_GROUP_RECEIVE_BURST 16
#define ZEXT_LIMIT_ADVANCED_CACHE_BYTES 4194304
#define ZEXT_LIMIT_MAX_ADVANCED_PUBLISHERS 100
#define ZEXT_LIMIT_MAX_ADVANCED_SUBSCRIBERS 100
#define ZEXT_LIMIT_MAX_SAMPLE_MISS_LISTENERS 4
#define ZEXT_LIMIT_MAX_ADVANCED_SOURCES 1024
#define ZEXT_LIMIT_ADVANCED_SUBSCRIBER_PENDING_BYTES 1048576
#define ZEXT_LIMIT_MAX_LOCATOR_LEN 270
#define ZEXT_LIMIT_MAX_GROUP_ENDPOINT_LEN 96
#define ZEXT_LIMIT_MAX_RAWETH_ENDPOINT_LEN 160
#define ZEXT_LIMIT_MAX_GROUP_MEMBERS 1000
#define ZEXT_LIMIT_MAX_SESSION_GROUPS 4
#define ZEXT_LIMIT_MAX_MEMBER_KEYEXPRS 65535
#define ZEXT_LIMIT_MAX_GOSSIP_NODES 16
#define ZEXT_LIMIT_MAX_GOSSIP_LOCATORS 4
#define ZEXT_LIMIT_MAX_SCOUT_INTERFACES 10
#define ZEXT_LIMIT_MAX_STATIC_CONNECT 8
#define ZEXT_LIMIT_LINK_INTERFACES 4
#define ZEXT_LIMIT_LINK_INTERFACE_NAME_BYTES 40
#define ZEXT_LIMIT_LINK_COMMON_NAME_BYTES 256
#define ZEXT_LIMIT_MAX_FACE_LINKS 8
#define ZEXT_LIMIT_MAX_PEER_NODES 0
#define ZEXT_LIMIT_MAX_FACES 10
#define ZEXT_LIMIT_MAX_ACCEPT_PENDING 1
#define ZEXT_LIMIT_ROUTER_MAX_SUBSCRIBERS 64
#define ZEXT_LIMIT_ROUTER_MAX_QUERYABLES 64
#define ZEXT_LIMIT_ROUTER_MAX_TOKENS 64
#define ZEXT_LIMIT_ROUTER_MAX_INTERESTS 64
#define ZEXT_LIMIT_RX_POOL_BUFFERS 1000
#define ZEXT_LIMIT_REASSEMBLY_CHAINS 3
#define ZEXT_LIMIT_SESSION_MAX_PEER_KEYEXPR_ALIASES 65535
#define ZEXT_LIMIT_SESSION_MAX_REMOTE_DECLS 65535
#define ZEXT_LIMIT_SESSION_MAX_INBOUND_SUB_INTERESTS 65535
#define ZEXT_LIMIT_QUERIER_MAX_PENDING_QUERIES 0 /* 0: no bound */
#define ZEXT_LIMIT_WAIT_BEFORE_DROP_US 100000
#define ZEXT_LIMIT_WAIT_BEFORE_CLOSE_US 5000000
#define ZEXT_LIMIT_TX_NO_PROGRESS_WINDOW_US 5000000
#define ZEXT_LIMIT_TX_EXPIRY_CLOSE_AFTER 0 /* 0: no bound */
#define ZEXT_LIMIT_LINK_TX_NO_PROGRESS_MS 0
#define ZEXT_LIMIT_DATAGRAM_FRAGMENT_BURST 0
#define ZEXT_LIMIT_DATAGRAM_FRAGMENT_GAP_US 0
#define ZEXT_LIMIT_LINK_CLOSE_LINGER_US 10000000
#define ZEXT_LIMIT_QUERY_PARAMETERS_MAX_BYTES 0 /* 0: no bound */
#define ZEXT_LIMIT_QUERY_ATTACHMENT_MAX_BYTES 0 /* 0: no bound */
#define ZEXT_LIMIT_HANDSHAKE_COOKIE_BYTES 176
#define ZEXT_LIMIT_PICO_TX_QUEUE_SIZE 8
#define ZEXT_LIMIT_SNAPSHOT_PERIOD_MS 1000
#define ZEXT_LIMIT_SNAPSHOT_HISTOGRAM_BUCKETS 24
#define ZEXT_LIMIT_SUPERVISION_CHECKPOINTS 4
#define ZEXT_LIMIT_E2E_SUPERVISED_STREAMS 32
#define ZEXT_LIMIT_APP_LINK_QUEUE_BYTES 2050
#define ZEXT_LIMIT_SERIALIZE_QUOTA_BYTES 0
#define ZEXT_LIMIT_EVENT_RING_SLOTS 64
#define ZEXT_LIMIT_EVENT_RECORD_ARGS 4
#define ZEXT_LIMIT_LOG_RECORDS_HELD 32
#define ZEXT_LIMIT_LOG_MESSAGE_BYTES 256
#define ZEXT_LIMIT_CLOCK_SOURCES 1
#define ZEXT_LIMIT_E2E_SENDER_SLOTS 8
#define ZEXT_LIMIT_REPLAY_DEPTH_MAX 32
#define ZEXT_LIMIT_MESSAGE_CATALOG_ENTRIES 64
#define ZEXT_LIMIT_CATALOG_REPLAY_DEPTH_MAX 32
#define ZEXT_LIMIT_INSTANCE_KEY_FIELDS 2
#define ZEXT_LIMIT_INSTANCES_PER_MESSAGE 32
#define ZEXT_LIMIT_CLOCK_MAX_FORWARD_STEP_MS 500
#define ZEXT_LIMIT_DECLARATION_SYNC_BURST_MESSAGES 8
#define ZEXT_LIMIT_DECLARATION_SYNC_FINAL_TIMEOUT_MS 1000
#define ZEXT_LIMIT_DECLARATION_SYNC_INTERVAL_MS 1
#define ZEXT_LIMIT_DECLARATION_SYNC_RX_NO_PROGRESS_MS 0
#define ZEXT_LIMIT_DECLARATION_SYNC_RETRY_INTERVAL_MS 0
#define ZEXT_LIMIT_DECLARATION_SYNC_TX_NO_PROGRESS_MS 0
#define ZEXT_LIMIT_HANDED_LEG_BYTES 4096
#define ZEXT_LIMIT_UDP_PORT_SLOTS 10
#define ZEXT_LIMIT_PICO_UNICAST_BATCH_BYTES 2048
#define ZEXT_LIMIT_PICO_MULTICAST_BATCH_BYTES 2048
#define ZEXT_LIMIT_PICO_LEASE_MS 10000
#define ZEXT_LIMIT_PICO_SOCKET_TIMEOUT_MS 100
#define ZEXT_LIMIT_PICO_CONNECT_TIMEOUT_MS 10000
#define ZEXT_LIMIT_RECONNECT_INTERVAL_MS 1000
#define ZEXT_LIMIT_RECONNECT_ATTEMPT_TIMEOUT_MS 0
#define ZEXT_LIMIT_MULTICAST_REOPEN_INTERVAL_MS 1000
#define ZEXT_LIMIT_PICO_FRAG_MAX_BYTES 4096
#define ZEXT_LIMIT_PICO_ACCEPT_TIMEOUT_MS 1000
#define ZEXT_LIMIT_PICO_KEEPALIVES_PER_LEASE 3
#define ZEXT_LIMIT_QUIC_SENT_ROWS 16
#define ZEXT_LIMIT_QUIC_RANGE_ROWS 4
#define ZEXT_LIMIT_QUIC_SEND_RING_BYTES 2920
#define ZEXT_LIMIT_QUIC_RECEIVE_RING_BYTES 3072

#endif /* INCLUDE_ZENOH_PICO_CONFIG_H */
#define WZ_SYNTHETIC_EDIT 1
