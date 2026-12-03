/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * zext/version.h -- the build's conformance digest and the extension interface
 * between the library's core and the doors of the additional features.
 *
 * Part of zext.h, whose opening comment states the rules every declaration
 * here follows; a program includes zext.h after zenoh-pico.h.
 */

#ifndef INCLUDE_ZEXT_VERSION_H
#define INCLUDE_ZEXT_VERSION_H

#include "errors.h"

#ifdef __cplusplus
extern "C" {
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
const char *zext_conformance_digest(void);
#endif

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
 * struct_size to the bytes it wrote; a field its struct's paragraph names
 * as written by struct_size is written only into a struct whose struct_size
 * covers it, and read only where the struct_size written covers it. The major version moves when a function
 * or a field changes meaning or goes, the minor when one is added, a field
 * always at the end of its struct: a caller written against major M and
 * minor N runs over a library of major M and minor N or later. Nothing one
 * side allocates is freed by the other. */

#define ZEXT_INTERFACE_MAJOR 1
#define ZEXT_INTERFACE_MINOR 5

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
z_result_t zext_interface_version(zext_interface_version_t *out);
#endif

/* What the library says of a session, a closed one included (closed is then
 * 1): its replay policies (replay-reply-shape, replay-serve-holds-sends as 1
 * on and 0 off, replay-live-before-answer), whether a get it asks may be
 * addressed to one node (targeted-query on, in a build whose domain of it
 * holds on), how many queries one querier of it may have in flight (0 for no
 * bound), how many frames one instance's ring of a replay cache made on it
 * may keep (REPLAY_DEPTH_MAX, 0 for no bound; added in minor version 1), and
 * whether it holds a key it declares, asks or sends to the outbound key gate
 * (outbound-key-canon on, in a build that has the gate; a door that judges a
 * key before it reaches the session judges it then, and only then; added in
 * minor version 5). 40 bytes on a 64-bit target, 32 on a 32-bit one.
 * outbound_key_canon is written by struct_size: a struct of the 32 or 24
 * bytes that end at replay_depth_max is answered without it, its struct_size
 * then those bytes, and a caller whose struct_size comes back short of it,
 * a library of an earlier minor version included, reads the gate as off.
 *
 * Z_OK; ZEXT_ERR_NULL for a NULL out, a NULL session or the gravestone;
 * Z_EINVAL for a struct_size short of replay_depth_max's end. */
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
    bool outbound_key_canon;
    uint8_t reserved_tail[7];
} zext_session_facts_t;
#if ((defined(WZ_FEATURE_E2E_SENDER) && WZ_FEATURE_E2E_SENDER == 1) || \
    (defined(WZ_FEATURE_E2E_RECEIVER) && WZ_FEATURE_E2E_RECEIVER == 1) || \
    (defined(WZ_FEATURE_E2E_SUPERVISION) && \
    WZ_FEATURE_E2E_SUPERVISION == 1) || (defined(WZ_FEATURE_INSTANCE_KEY) && \
    WZ_FEATURE_INSTANCE_KEY == 1) || (defined(WZ_FEATURE_MESSAGE_CATALOG) && \
    WZ_FEATURE_MESSAGE_CATALOG == 1) || (defined(WZ_FEATURE_REPLAY_CACHE) && \
    WZ_FEATURE_REPLAY_CACHE == 1)) && defined(Z_FEATURE_QUERY) && \
    Z_FEATURE_QUERY == 1
z_result_t zext_interface_session_facts(const z_loaned_session_t *session,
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
z_result_t zext_interface_runtime_facts(zext_runtime_facts_t *out);

/* Where the bytes of a payload are, in place: the library keeps a payload in
 * one buffer, so the view is the whole payload, copied from nothing and
 * valid while the loan is; an empty payload is a length of 0.
 *
 * Z_OK; ZEXT_ERR_NULL for a NULL data or len, and for a NULL payload or the
 * gravestone, with *data NULL and *len 0. */
z_result_t zext_interface_bytes_view(const z_loaned_bytes_t *bytes,
                                       const uint8_t **data, size_t *len);

/* Run body(context) on the calling thread as one of the program's callbacks:
 * a call of this library that waits for the program's callbacks to finish
 * (an undeclare, a close) and is made from inside body returns without
 * waiting, as it does from a callback the library runs itself, since the
 * wait would be for the callback that is waiting.
 *
 * Z_OK once body returned; ZEXT_ERR_NULL for a NULL body, which runs nothing;
 * ZEXT_ERR_SYSTEM_OUT_OF_MEMORY, running nothing, when the library marks the
 * threads in callbacks in a table of fixed room (a build without std) and
 * other threads fill it (zext_callbacks_refused). */
z_result_t zext_interface_run_in_callback(void (*body)(void *context),
                                            void *context);

/* z_declare_queryable, but as a history cache's (a replay publisher's): the
 * queryable's row is one the session's open kept for caches
 * (MAX_HISTORY_QUERYABLES) while the session's share of them has one, and
 * otherwise one of MAX_QUERYABLES, as an application's queryable takes.
 * Answers, and consumes callback, as z_declare_queryable does. Added in minor
 * version 4. */
#if defined(WZ_FEATURE_REPLAY_CACHE) && WZ_FEATURE_REPLAY_CACHE == 1
z_result_t zext_interface_declare_history_queryable(
    const z_loaned_session_t *session, z_owned_queryable_t *queryable,
    const z_loaned_keyexpr_t *keyexpr, z_moved_closure_query_t *callback,
    const z_queryable_options_t *options);
#endif

/* The major version, as the name of a function that answers it: a library of
 * the additional features built apart from this one calls it, so the system's
 * loader does not load that library over a library of another major version,
 * whose function has another name. */
uint16_t zext_interface_major_1(void);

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
 * minor one; ZEXT_ERR_UNSUPPORTED (-3) when it does not, out written all the
 * same with the version the doors need; ZEXT_ERR_NULL for a NULL out; Z_EINVAL
 * for a struct_size smaller than the struct, nothing written. */
z_result_t zext_additional_interface(zext_interface_version_t *out);
#endif

#ifdef __cplusplus
}
#endif

#endif /* INCLUDE_ZEXT_VERSION_H */
