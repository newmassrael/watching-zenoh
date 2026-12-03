/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * zext/version.h -- which library a program runs on: its ABI major, its
 * revision, the layout of the structs a program allocates, its engine and
 * the capabilities it was built with; the build's conformance digest; and the
 * extension interface between the library's core and the doors of the
 * additional features.
 *
 * Part of zext.h, whose opening comment states the rules every declaration
 * here follows; a program includes zext.h after zenoh-pico.h.
 */

#ifndef INCLUDE_ZEXT_VERSION_H
#define INCLUDE_ZEXT_VERSION_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include "api.h"
#include "errors.h"

#ifdef __cplusplus
extern "C" {
#endif

/* ================================================ constants
 *
 * THE VERSION (rules V1, V2 and V5 of docs/design/zext-conventions.md). A
 * program sees two numbers of this library and no other.
 *
 * ZEXT_ABI_MAJOR names the library's file: <name>-1.dll on Windows, the
 * SONAME lib<name>.so.1 elsewhere. It moves only when a door or a struct
 * changes in a way a program built against the previous major cannot
 * survive, and a library of a new major is a new file, which can be
 * installed beside the old one. Within one major the doors a build of a
 * capability exports never shrink: a door, once exported, stays exported by
 * every later revision's build of that capability.
 *
 * ZEXT_ABI_REVISION is one integer that moves with every addition to the
 * zext surface and every change of it, and never moves back. A door, a
 * member or a constant says the revision it arrived in ("since revision N"),
 * so a program that needs it tests one number: #if ZEXT_ABI_REVISION >= N at
 * compile time, info.revision >= N at run time.
 *
 * Both are what the program was compiled against. What it runs on is
 * answered by zext_version_info, below, whose description gives the check a
 * program makes at start-up. */
#define ZEXT_ABI_MAJOR 1
#define ZEXT_ABI_REVISION 10

/* THE LAYOUT. A switch of zenoh-pico's that changes the size of a struct a
 * program allocates makes the library one arm of the header among several,
 * and a program runs only on a library of the arm it was compiled against.
 * zext_version_info_t's layout holds one bit per such switch the library was
 * built with, and one for a 64-bit pointer. Since revision 11. */
typedef uint32_t zext_layout_t;
#define ZEXT_LAYOUT_MULTI_THREAD ((zext_layout_t)1u << 0)
#define ZEXT_LAYOUT_UNSTABLE_API ((zext_layout_t)1u << 1)
#define ZEXT_LAYOUT_LOCAL_SUBSCRIBER ((zext_layout_t)1u << 2)
#define ZEXT_LAYOUT_LOCAL_QUERYABLE ((zext_layout_t)1u << 3)
#define ZEXT_LAYOUT_ADMIN_SPACE ((zext_layout_t)1u << 4)
#define ZEXT_LAYOUT_POINTER_64 ((zext_layout_t)1u << 5)

/* The layout of the header this program is compiled against: the bits
 * above, read from the zenoh-pico config.h it includes and from the width of
 * its pointers. ZEXT_LAYOUT is what a library of the same arm answers. The
 * ZEXT_LAYOUT_HEADER_* parts exist only to build it. Since revision 11. */
#if defined(Z_FEATURE_MULTI_THREAD) && Z_FEATURE_MULTI_THREAD == 1
#define ZEXT_LAYOUT_HEADER_MULTI_THREAD ZEXT_LAYOUT_MULTI_THREAD
#else
#define ZEXT_LAYOUT_HEADER_MULTI_THREAD ((zext_layout_t)0)
#endif
#if defined(Z_FEATURE_UNSTABLE_API)
#define ZEXT_LAYOUT_HEADER_UNSTABLE_API ZEXT_LAYOUT_UNSTABLE_API
#else
#define ZEXT_LAYOUT_HEADER_UNSTABLE_API ((zext_layout_t)0)
#endif
#if defined(Z_FEATURE_LOCAL_SUBSCRIBER) && Z_FEATURE_LOCAL_SUBSCRIBER == 1
#define ZEXT_LAYOUT_HEADER_LOCAL_SUBSCRIBER ZEXT_LAYOUT_LOCAL_SUBSCRIBER
#else
#define ZEXT_LAYOUT_HEADER_LOCAL_SUBSCRIBER ((zext_layout_t)0)
#endif
#if defined(Z_FEATURE_LOCAL_QUERYABLE) && Z_FEATURE_LOCAL_QUERYABLE == 1
#define ZEXT_LAYOUT_HEADER_LOCAL_QUERYABLE ZEXT_LAYOUT_LOCAL_QUERYABLE
#else
#define ZEXT_LAYOUT_HEADER_LOCAL_QUERYABLE ((zext_layout_t)0)
#endif
#if defined(Z_FEATURE_ADMIN_SPACE) && Z_FEATURE_ADMIN_SPACE == 1
#define ZEXT_LAYOUT_HEADER_ADMIN_SPACE ZEXT_LAYOUT_ADMIN_SPACE
#else
#define ZEXT_LAYOUT_HEADER_ADMIN_SPACE ((zext_layout_t)0)
#endif
#if UINTPTR_MAX > 0xFFFFFFFFu
#define ZEXT_LAYOUT_HEADER_POINTER_64 ZEXT_LAYOUT_POINTER_64
#else
#define ZEXT_LAYOUT_HEADER_POINTER_64 ((zext_layout_t)0)
#endif
#define ZEXT_LAYOUT                                                          \
    ((zext_layout_t)(ZEXT_LAYOUT_HEADER_MULTI_THREAD |                      \
                     ZEXT_LAYOUT_HEADER_UNSTABLE_API |                      \
                     ZEXT_LAYOUT_HEADER_LOCAL_SUBSCRIBER |                  \
                     ZEXT_LAYOUT_HEADER_LOCAL_QUERYABLE |                   \
                     ZEXT_LAYOUT_HEADER_ADMIN_SPACE |                       \
                     ZEXT_LAYOUT_HEADER_POINTER_64))

/* THE ENGINE the library runs its sessions on: the cooperative engine, which
 * every C ABI preset builds, or the tokio engine. Since revision 11. */
typedef uint32_t zext_engine_t;
#define ZEXT_ENGINE_COOPERATIVE ((zext_engine_t)1)
#define ZEXT_ENGINE_TOKIO ((zext_engine_t)2)

/* THE CAPABILITIES (rule D1). Each capability of the library has a stable
 * id, declared here in every build whatever the build has: an id is a
 * constant and costs nothing in the library. An id is never reused and never
 * renumbered; a new capability takes the next number. 0 is no capability.
 * zext_capability_present answers whether the library a program runs on was
 * built with one. Since revision 11. */
typedef uint32_t zext_capability_t;
#define ZEXT_CAP_LINK_UDP ((zext_capability_t)1)
#define ZEXT_CAP_SCOUT ((zext_capability_t)2)
#define ZEXT_CAP_PEER ((zext_capability_t)3)
#define ZEXT_CAP_MULTICAST_TRANSPORT ((zext_capability_t)4)
#define ZEXT_CAP_MULTICAST_DECLARATIONS ((zext_capability_t)5)
#define ZEXT_CAP_RAWETH_TRANSPORT ((zext_capability_t)6)
#define ZEXT_CAP_QUERY ((zext_capability_t)7)
#define ZEXT_CAP_QUERYABLE ((zext_capability_t)8)
#define ZEXT_CAP_LIVELINESS ((zext_capability_t)9)
#define ZEXT_CAP_LIVELINESS_GET ((zext_capability_t)10)
#define ZEXT_CAP_ADVANCED ((zext_capability_t)11)
#define ZEXT_CAP_ADVANCED_SOURCE_RETENTION ((zext_capability_t)12)
#define ZEXT_CAP_ADVANCED_NODE_CLOCK ((zext_capability_t)13)
#define ZEXT_CAP_ADVANCED_TIME_GRAMMAR ((zext_capability_t)14)
#define ZEXT_CAP_ADVANCED_MISS_SELF_RETRACT ((zext_capability_t)15)
#define ZEXT_CAP_SCOUT_GROUP_SOCKET ((zext_capability_t)16)
#define ZEXT_CAP_SCOUT_RX_VERDICTS ((zext_capability_t)17)
#define ZEXT_CAP_CLOCK_SOURCE ((zext_capability_t)18)
#define ZEXT_CAP_EVENT_RING ((zext_capability_t)19)
#define ZEXT_CAP_SUPERVISION ((zext_capability_t)20)
#define ZEXT_CAP_RESOURCE_SNAPSHOT ((zext_capability_t)21)
#define ZEXT_CAP_SESSION_MEMORY ((zext_capability_t)22)
#define ZEXT_CAP_DECLARATIONS_SYNCED_EVENT ((zext_capability_t)23)
#define ZEXT_CAP_REMOTE_DECLARATION_WATCH ((zext_capability_t)24)
#define ZEXT_CAP_GOSSIP ((zext_capability_t)25)
#define ZEXT_CAP_UNSTABLE_API ((zext_capability_t)26)
#define ZEXT_CAP_CONNECTIVITY ((zext_capability_t)27)
#define ZEXT_CAP_LINK_EVENT_CAUSE ((zext_capability_t)28)
#define ZEXT_CAP_LINK_FACTS ((zext_capability_t)29)
#define ZEXT_CAP_ADMIN_SPACE ((zext_capability_t)30)
#define ZEXT_CAP_LOCAL_SUBSCRIBER ((zext_capability_t)31)
#define ZEXT_CAP_LOCAL_QUERYABLE ((zext_capability_t)32)
#define ZEXT_CAP_MULTI_THREAD ((zext_capability_t)33)
#define ZEXT_CAP_SESSION_STEP ((zext_capability_t)34)
#define ZEXT_CAP_CONFIG_DRIVE ((zext_capability_t)35)
#define ZEXT_CAP_REDECLARE ((zext_capability_t)36)
#define ZEXT_CAP_TRANSMIT_HOLD ((zext_capability_t)37)
#define ZEXT_CAP_OPEN_DECLARED ((zext_capability_t)38)
#define ZEXT_CAP_LINK_PEER ((zext_capability_t)39)
#define ZEXT_CAP_GET_TO_PEER ((zext_capability_t)40)
#define ZEXT_CAP_GET_OPTIONS ((zext_capability_t)41)
#define ZEXT_CAP_CALLBACKS_REFUSED ((zext_capability_t)42)
#define ZEXT_CAP_LOCALITY_CHECK ((zext_capability_t)43)
#define ZEXT_CAP_ENCODING_PARTS ((zext_capability_t)44)
#define ZEXT_CAP_PUBLICATION_OPTIONS ((zext_capability_t)45)
#define ZEXT_CAP_PUBLISHER_SETTINGS ((zext_capability_t)46)
#define ZEXT_CAP_LINK_TLS ((zext_capability_t)47)
#define ZEXT_CAP_TLS_MBEDTLS ((zext_capability_t)48)
#define ZEXT_CAP_E2E_SENDER ((zext_capability_t)49)
#define ZEXT_CAP_E2E_RECEIVER ((zext_capability_t)50)
#define ZEXT_CAP_E2E_SENDER_DEMUX ((zext_capability_t)51)
#define ZEXT_CAP_INSTANCE_KEY ((zext_capability_t)52)
#define ZEXT_CAP_SEGMENT_SENDER ((zext_capability_t)53)
#define ZEXT_CAP_E2E_SUPERVISION ((zext_capability_t)54)
#define ZEXT_CAP_REPLAY_CACHE ((zext_capability_t)55)
#define ZEXT_CAP_MESSAGE_CATALOG ((zext_capability_t)56)
#define ZEXT_CAP_MESSAGE_PAYLOAD ((zext_capability_t)57)
#define ZEXT_CAP_PROTO_TEXT ((zext_capability_t)58)
#define ZEXT_CAP_APP_TRANSPORT ((zext_capability_t)59)
#define ZEXT_CAP_TIME_BASE ((zext_capability_t)60)
#define ZEXT_CAP_OBJECT_POOL ((zext_capability_t)61)
#define ZEXT_CAP_OBJECT_POOL_REGION ((zext_capability_t)62)
#define ZEXT_CAP_PLACED_CHANNELS ((zext_capability_t)63)
#define ZEXT_CAP_SHARED_KEY_IDS ((zext_capability_t)64)
#define ZEXT_CAP_LINK_SETTINGS ((zext_capability_t)65)
#define ZEXT_CAP_SWITCH_DOORS ((zext_capability_t)66)
#define ZEXT_CAP_PUBLISH_RETRY ((zext_capability_t)67)
#define ZEXT_CAP_KEYEXPR_ON_LINKS ((zext_capability_t)68)
#define ZEXT_CAP_MATCHING_LINKS ((zext_capability_t)69)
#define ZEXT_CAP_LINK_SET_READS ((zext_capability_t)70)
#define ZEXT_CAP_ENTITY_LINK_TABLE ((zext_capability_t)71)
#define ZEXT_CAP_TOKEN_STATE ((zext_capability_t)72)
#define ZEXT_CAP_KEY_SET_CLOSED ((zext_capability_t)73)
#define ZEXT_CAP_CONFIG_POLICY ((zext_capability_t)74)
#define ZEXT_CAP_CONFORMANCE_DIGEST ((zext_capability_t)75)
#define ZEXT_CAP_CAPABILITY_QUERY ((zext_capability_t)76)
#define ZEXT_CAP_CONFIG_DOCUMENT ((zext_capability_t)77)
#define ZEXT_CAP_DEVICE_REQUIRES ((zext_capability_t)78)
#define ZEXT_CAP_TX_PROBE ((zext_capability_t)79)
#define ZEXT_CAP_TX_EXPIRY_RUN ((zext_capability_t)80)
#define ZEXT_CAP_TX_FRAGMENT_CREDIT ((zext_capability_t)81)
#define ZEXT_CAP_TX_HELD_WAIT ((zext_capability_t)82)
#define ZEXT_CAP_TX_STREAM_OWED ((zext_capability_t)83)
#define ZEXT_CAP_DIAL_IN_FLIGHT ((zext_capability_t)84)
#define ZEXT_CAP_DIAL_ADDRESS_READER ((zext_capability_t)85)
#define ZEXT_CAP_CONFIG_LIMITS ((zext_capability_t)86)
#define ZEXT_CAP_INTEREST_FUTURE ((zext_capability_t)87)
#define ZEXT_CAP_INTEREST_ANSWER ((zext_capability_t)88)
#define ZEXT_CAP_MULTICAST_LOCATOR_KEYS ((zext_capability_t)89)
#define ZEXT_CAP_QUERY_REPLIES_WITH_FINAL ((zext_capability_t)90)
#define ZEXT_CAP_MULTICAST_SEND_HOLD ((zext_capability_t)91)
#define ZEXT_CAP_UDP_LISTEN ((zext_capability_t)92)
#define ZEXT_CAP_LINK_ADMISSION ((zext_capability_t)93)
#define ZEXT_CAP_ACCEPT_COOKIE ((zext_capability_t)94)
#define ZEXT_CAP_FACE_SEND_PLACES ((zext_capability_t)95)
#define ZEXT_CAP_HANDSHAKE_REGIONS ((zext_capability_t)96)
#define ZEXT_CAP_EXT_BODY_RULES ((zext_capability_t)97)
#define ZEXT_CAP_OUTBOUND_KEY_CANON ((zext_capability_t)98)
#define ZEXT_CAP_SCOUTING_EXT_READ_PAST ((zext_capability_t)99)

/* ================================================ types */

/* Which library this is, as zext_version_info writes it. 24 bytes on a
 * 64-bit target, 20 on a 32-bit one. Since revision 11.
 *
 *   abi_major  the library's ABI major (ZEXT_ABI_MAJOR of its header)
 *   revision   the library's revision (ZEXT_ABI_REVISION of its header)
 *   layout     the ZEXT_LAYOUT_* bits of the arm the library is
 *   engine     a ZEXT_ENGINE_* */
typedef struct zext_version_info_t {
    size_t struct_size;
    uint32_t abi_major;
    uint32_t revision;
    zext_layout_t layout;
    zext_engine_t engine;
} zext_version_info_t;

/* ================================================ doors */

/* Which library the program runs on, written into out, whose struct_size the
 * program has set (zext.h, SIZED STRUCTS). Exported by every build of the
 * library, whatever its capabilities, so a program can always ask. Since
 * revision 11.
 *
 * The check a program makes at start-up, before any other call of this
 * library:
 *
 *     zext_version_info_t info = {.struct_size = sizeof info};
 *     if (zext_version_info(&info) != Z_OK
 *         || info.abi_major != ZEXT_ABI_MAJOR
 *         || info.revision < ZEXT_ABI_REVISION
 *         || info.layout != ZEXT_LAYOUT) {
 *         ... the library is not one this program was built for: stop ...
 *     }
 *
 * The header says what the program was compiled against and only this call
 * says what it runs on: a library of an older revision may lack a door or a
 * member the header declares, and a library of another arm lays the program's
 * structs out otherwise, which turns the first sized call into a crash rather
 * than an error. A library of a later revision than the header answers every
 * door and member the header declares, as the header declares it.
 *
 * Z_OK; ZEXT_ERR_NULL for a NULL out; Z_EINVAL for a struct_size short of
 * the struct, nothing written. */
ZEXT_API z_result_t ZEXT_CALL zext_version_info(zext_version_info_t *out);

/* Whether the library was built with the capability cap (a ZEXT_CAP_*). An
 * id this library does not know, 0 among them, answers false. A program that
 * a library of several builds may run under asks before it calls a door of a
 * capability, where a program that links one known build names the
 * capability's WZ_FEATURE_* macro at compile time instead. In a build with
 * the capability-query capability (off in the MCU presets, on in the host
 * profiles that carry the extension doors). Since revision 11. */
#if defined(WZ_FEATURE_CAPABILITY_QUERY) && WZ_FEATURE_CAPABILITY_QUERY == 1
ZEXT_API bool ZEXT_CALL zext_capability_present(zext_capability_t cap);
#endif

/* The conformance digest of this build, read from the configuration it
 * was built with: "sha256:" and 64 lowercase hex digits, NUL-terminated and
 * static. It is the digest of the conformance statement of the configuration
 * the library was built with (build-statement.json in a package: every
 * capability of the ABI and whether the build has it, every limit and policy
 * value), so a
 * tester holding a statement can tell whether this library is that build.
 * In a build with the conformance-digest capability (on in a build that
 * names nothing, off in the zenoh-pico preset). */
#if defined(WZ_FEATURE_CONFORMANCE_DIGEST) && WZ_FEATURE_CONFORMANCE_DIGEST == 1
ZEXT_API const char *ZEXT_CALL zext_conformance_digest(void);
#endif

/* The type of each door above, for a program that looks the door up in a
 * library it loads itself (GetProcAddress, dlsym): declared in every build,
 * as a type is. Since revision 11. */
typedef z_result_t (ZEXT_CALL *zext_pfn_version_info_t)(zext_version_info_t *out);
typedef bool (ZEXT_CALL *zext_pfn_capability_present_t)(zext_capability_t cap);
typedef const char *(ZEXT_CALL *zext_pfn_conformance_digest_t)(void);

/* ================================================ the extension interface
 *
 * What the doors of the additional features (end-to-end protection,
 * reception supervision, instance keys, the replay cache, the message
 * catalog) ask of the library beyond the drop-in API, as a versioned C
 * interface: those doors reach a session through the drop-in API and these
 * functions only, so a library of those features built apart from this one
 * calls the same. Part of the unstable surface, and present only in a build
 * with any of those capabilities; zext_interface_session_facts also needs
 * the query plane, which every door that reads it has, and
 * zext_interface_declare_history_queryable the replay cache.
 *
 * Each struct states its size in its first field: the caller sets
 * struct_size to the size of the struct it was compiled with; the library
 * refuses a struct smaller than its own version's with Z_EINVAL and writes
 * nothing, and otherwise writes the fields of its version and sets
 * struct_size to the bytes it wrote. The interface has a version of its own,
 * ZEXT_INTERFACE_MAJOR and ZEXT_INTERFACE_MINOR, which a library of those
 * features reads from zext_spi.h: a program is not party to this interface,
 * and sees only the ABI major and the revision above (V2). Nothing one side
 * allocates is freed by the other. */

typedef struct zext_interface_version_t {
    uint32_t struct_size;
    uint16_t major;
    uint16_t minor;
} zext_interface_version_t;

/* Z_OK; ZEXT_ERR_NULL for a NULL out; Z_EINVAL as above. */
#if (defined(WZ_FEATURE_E2E_SENDER) && WZ_FEATURE_E2E_SENDER == 1) || \
    (defined(WZ_FEATURE_E2E_RECEIVER) && WZ_FEATURE_E2E_RECEIVER == 1) || \
    (defined(WZ_FEATURE_E2E_SUPERVISION) && \
    WZ_FEATURE_E2E_SUPERVISION == 1) || (defined(WZ_FEATURE_INSTANCE_KEY) && \
    WZ_FEATURE_INSTANCE_KEY == 1) || (defined(WZ_FEATURE_MESSAGE_CATALOG) && \
    WZ_FEATURE_MESSAGE_CATALOG == 1) || (defined(WZ_FEATURE_REPLAY_CACHE) && \
    WZ_FEATURE_REPLAY_CACHE == 1)
ZEXT_API z_result_t ZEXT_CALL
zext_interface_version(zext_interface_version_t *out);
#endif

/* What the library says of a session, a closed one included (closed is then
 * 1): its replay policies (replay-reply-shape, replay-serve-holds-sends as 1
 * on and 0 off, replay-live-before-answer), whether a get it asks may be
 * addressed to one node (targeted-query on, in a build whose domain of it
 * holds on), how many queries one querier of it may have in flight (0 for no
 * bound), and how many frames one instance's ring of a replay cache made on it
 * may keep (REPLAY_DEPTH_MAX, 0 for no bound; added in minor version 1). 32
 * bytes on a 64-bit target, 24 on a 32-bit one.
 *
 * Z_OK; ZEXT_ERR_NULL for a NULL out, a NULL session or the gravestone;
 * Z_EINVAL as above. */
typedef struct zext_session_facts_t {
    uint32_t struct_size;
    uint8_t closed;
    uint8_t replay_reply_shape;
    uint8_t replay_serve_holds_sends;
    uint8_t replay_live_before_answer;
    uint8_t targeted_query;
    uint8_t reserved[7];
    size_t querier_max_pending_queries;
    size_t replay_depth_max;
} zext_session_facts_t;
#if ((defined(WZ_FEATURE_E2E_SENDER) && WZ_FEATURE_E2E_SENDER == 1) || \
    (defined(WZ_FEATURE_E2E_RECEIVER) && WZ_FEATURE_E2E_RECEIVER == 1) || \
    (defined(WZ_FEATURE_E2E_SUPERVISION) && \
    WZ_FEATURE_E2E_SUPERVISION == 1) || (defined(WZ_FEATURE_INSTANCE_KEY) && \
    WZ_FEATURE_INSTANCE_KEY == 1) || (defined(WZ_FEATURE_MESSAGE_CATALOG) && \
    WZ_FEATURE_MESSAGE_CATALOG == 1) || (defined(WZ_FEATURE_REPLAY_CACHE) && \
    WZ_FEATURE_REPLAY_CACHE == 1)) && defined(Z_FEATURE_QUERY) && \
    Z_FEATURE_QUERY == 1
ZEXT_API z_result_t ZEXT_CALL
zext_interface_session_facts(const z_loaned_session_t *session,
                             zext_session_facts_t *out);
#endif

/* What the library says of the process's runtime: the rows its limits lend
 * each machine a door of the additional features makes, how many messages
 * one message catalog may declare (MESSAGE_CATALOG_ENTRIES) and how many
 * streams one reception supervisor may hold (E2E_SUPERVISED_STREAMS). A door
 * asks it when it makes a machine, so the process's limits are taken from
 * then on (zext_runtime_limits_document). Added in minor version 2. 24
 * bytes on a 64-bit target, 16 on a 32-bit one.
 *
 * Z_OK; ZEXT_ERR_NULL for a NULL out; Z_EINVAL as above, nothing taken. */
typedef struct zext_runtime_facts_t {
    uint32_t struct_size;
    uint32_t reserved;
    size_t message_catalog_entries;
    size_t e2e_supervised_streams;
} zext_runtime_facts_t;
#if (defined(WZ_FEATURE_E2E_SENDER) && WZ_FEATURE_E2E_SENDER == 1) || \
    (defined(WZ_FEATURE_E2E_RECEIVER) && WZ_FEATURE_E2E_RECEIVER == 1) || \
    (defined(WZ_FEATURE_E2E_SUPERVISION) && \
    WZ_FEATURE_E2E_SUPERVISION == 1) || (defined(WZ_FEATURE_INSTANCE_KEY) && \
    WZ_FEATURE_INSTANCE_KEY == 1) || (defined(WZ_FEATURE_MESSAGE_CATALOG) && \
    WZ_FEATURE_MESSAGE_CATALOG == 1) || (defined(WZ_FEATURE_REPLAY_CACHE) && \
    WZ_FEATURE_REPLAY_CACHE == 1)
ZEXT_API z_result_t ZEXT_CALL
zext_interface_runtime_facts(zext_runtime_facts_t *out);

/* Where the bytes of a payload are, in place: the library keeps a payload in
 * one buffer, so the view is the whole payload, copied from nothing and
 * valid while the loan is; an empty payload is a length of 0.
 *
 * Z_OK; ZEXT_ERR_NULL for a NULL data or len, and for a NULL payload or the
 * gravestone, with *data NULL and *len 0. */
ZEXT_API z_result_t ZEXT_CALL
zext_interface_bytes_view(const z_loaned_bytes_t *bytes, const uint8_t **data,
                          size_t *len);

/* Run body(context) on the calling thread as one of the program's callbacks:
 * a call of this library that waits for the program's callbacks to finish
 * (an undeclare, a close) and is made from inside body returns without
 * waiting, as it does from a callback the library runs itself, since the
 * wait would be for the callback that is waiting.
 *
 * Z_OK once body returned; ZEXT_ERR_NULL for a NULL body, which runs nothing;
 * ZEXT_ERR_SYSTEM_OUT_OF_MEMORY, running nothing, when the library marks the
 * threads in callbacks in a table of fixed room (a build without std) and
 * other threads fill it (zext_callbacks_get_refused). */
ZEXT_API z_result_t ZEXT_CALL
zext_interface_run_in_callback(void (ZEXT_CALL *body)(void *context),
                               void *context);

/* z_declare_queryable, but as a history cache's (a replay publisher's): the
 * queryable's row is one the session's open kept for caches
 * (MAX_HISTORY_QUERYABLES) while the session's share of them has one, and
 * otherwise one of MAX_QUERYABLES, as an application's queryable takes.
 * Answers, and consumes callback, as z_declare_queryable does. Added in minor
 * version 4. */
#if defined(WZ_FEATURE_REPLAY_CACHE) && WZ_FEATURE_REPLAY_CACHE == 1
ZEXT_API z_result_t ZEXT_CALL zext_interface_declare_history_queryable(
    const z_loaned_session_t *session, z_owned_queryable_t *queryable,
    const z_loaned_keyexpr_t *keyexpr, z_moved_closure_query_t *callback,
    const z_queryable_options_t *options);
#endif

/* The major version, as the name of a function that answers it: a library of
 * the additional features built apart from this one calls it, so the system's
 * loader does not load that library over a library of another major version,
 * whose function has another name. */
ZEXT_API uint16_t ZEXT_CALL zext_interface_major_1(void);

/* ================================================ one library or two
 *
 * The doors of the additional features are in this library (the default
 * build) or in a library of their own beside it, built from the same sources
 * and the same feature list: the core and the additional library, which
 * reaches the core through the drop-in API and the extension interface above only. A
 * program is written the same for both: it links the one library, or the two.
 *
 * ACROSS THE TWO. A handle is opaque to the side that did not make it; what a
 * library allocates, that library frees (a refusal string an additional door
 * writes is made by the core's z_string_* and dropped by the program with the
 * core's z_string_drop; storage the program hands a door stays the program's);
 * no object of a language runtime (a FILE, a heap block of one C runtime to be
 * freed by another, a Rust value) crosses; and the version of the interface is
 * asked, by the loader through zext_interface_major_1 and at run time below.
 *
 * The version of the extension interface the doors of the additional features
 * were built against, written into out (struct_size set as above), compared
 * with the version this library's core answers. Present in a build with any
 * of those capabilities, in whichever library holds the doors.
 *
 * Z_OK when the core answers the same major version and the same or a later
 * minor one; ZEXT_ERR_UNSUPPORTED (-10) when it does not, out written all the
 * same with the version the doors need; ZEXT_ERR_NULL for a NULL out; Z_EINVAL
 * for a struct_size smaller than the struct, nothing written. */
ZEXT_API z_result_t ZEXT_CALL
zext_additional_interface(zext_interface_version_t *out);
#endif

#ifdef __cplusplus
}
#endif

#endif /* INCLUDE_ZEXT_VERSION_H */