/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * zext/catalog.h -- a deployment's message catalog, read from one JSON5
 * declaration.
 *
 * Part of zext.h, whose opening comment states the rules every declaration
 * here follows; a program includes zext.h after zenoh-pico.h.
 */

#ifndef INCLUDE_ZEXT_CATALOG_H
#define INCLUDE_ZEXT_CATALOG_H

#include "api.h"
#include "errors.h"
#include "e2e.h"

#ifdef __cplusplus
extern "C" {
#endif

/* ================================================ constants */

/* Whether a node publishes or subscribes to a message: bits, 0 for neither
 * (zext_message_catalog_get_direction). */
typedef uint8_t zext_message_direction_t;
#define ZEXT_MESSAGE_PUBLISHES ((zext_message_direction_t)1)
#define ZEXT_MESSAGE_SUBSCRIBES ((zext_message_direction_t)2)

/* The bits of zext_message_entry_t::has: what an entry states. */
typedef uint16_t zext_message_has_t;
#define ZEXT_MESSAGE_HAS_PERIOD ((zext_message_has_t)1)
#define ZEXT_MESSAGE_HAS_PROTECTION ((zext_message_has_t)2)
#define ZEXT_MESSAGE_HAS_SENDERS ((zext_message_has_t)4)
#define ZEXT_MESSAGE_HAS_INSTANCE_KEY ((zext_message_has_t)8)
#define ZEXT_MESSAGE_HAS_REPLAY ((zext_message_has_t)16)
#define ZEXT_MESSAGE_HAS_SUPERVISION ((zext_message_has_t)32)
#define ZEXT_MESSAGE_HAS_SEGMENT_PROFILE ((zext_message_has_t)64)

/* ================================================ the message catalog
 *
 * A deployment's messages, declared once as data: one JSON5 text names the
 * nodes, the e2e and segment profiles, and for each message its key
 * expression, its id, the nodes that publish and subscribe to it, its period
 * (none for an event message), its protection (a profile and the header
 * values), the senders a receiver binds its slots to, its instance key, its
 * replay depth, its supervision and its segment profile. The library reads
 * and judges it once; the program then asks, per message, for its entry and
 * for the pieces the other functions take, so one library serves every
 * deployment whose catalog it is given. The shape is the catalog's JSON
 * Schema, which a package of a build with the message-catalog capability
 * carries as config/message-catalog.schema.json.
 * Requires: message-catalog; the functions that make a sender, a receiver or
 * supervision rows also need e2e-sender, e2e-receiver or e2e-supervision.
 * Stable.
 *
 * A message and a node are named by their index: the place of the message in
 * the catalog's messages and of the node in its nodes. A catalog does not
 * change once read, so several threads may read one at once; a key expression
 * an entry points at lives as long as the catalog.
 * @arm(single-threaded)
 * A call of a session's functions on another thread meanwhile is a second call
 * at once (session.h).
 * @arm-end
 */

typedef struct zext_owned_message_catalog_t {
  void *_handle;
} zext_owned_message_catalog_t;
typedef struct zext_loaned_message_catalog_t {
  void *_handle;
} zext_loaned_message_catalog_t;
typedef struct zext_moved_message_catalog_t {
  zext_owned_message_catalog_t _this;
} zext_moved_message_catalog_t;

/* One message's entry. A number whose has bit is clear is 0. */
typedef struct zext_message_entry_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  const char *key_expr;   /* the literal key it is put on, valid while the
                             catalog lives */
  uint32_t id;
  uint32_t period_ms;     /* 0 for an event message */
  uint32_t replay_depth;  /* 0 for no replay */
  uint32_t senders;       /* how many senders its receivers bind slots to */
  uint16_t supervision_factor; /* 0 when its reception is not supervised */
  zext_message_has_t has; /* ZEXT_MESSAGE_HAS_* */
  bool supervision_awaited; /* whether a stream can be lost before its
                               first reception */
  uint8_t reserved[3];
} zext_message_entry_t;

/* Read and judge the catalog text, against the process's
 * MESSAGE_CATALOG_ENTRIES, CATALOG_REPLAY_DEPTH_MAX, E2E_SENDER_SLOTS,
 * INSTANCE_KEY_FIELDS and INSTANCES_PER_MESSAGE
 * (zext_runtime_limits_apply_document); a session's replay cache judges a
 * message's depth again against its REPLAY_DEPTH_MAX. this_ holds
 * the null state on every error; refusal may be NULL and, on
 * ZEXT_ERR_CONFIG_INVALID_VALUE (-89), holds why: the refusal's word (the
 * schema's `x-zext-refusals`, such as duplicate_id or replay_depth_out_of_range),
 * the JSON pointer to the place, and a sentence.
 *
 * Z_OK; ZEXT_ERR_NULL for a NULL this_ or text; Z_EINVAL (-75) for text that is
 * not UTF-8; ZEXT_ERR_CONFIG_INVALID_VALUE for a catalog refused;
 * ZEXT_ERR_SYSTEM_OUT_OF_MEMORY (-78), refusal left null, when the heap has no
 * room for the catalog or for the reason. */
#if defined(ZEXT_FEATURE_MESSAGE_CATALOG) && ZEXT_FEATURE_MESSAGE_CATALOG == 1
ZEXT_API z_result_t ZEXT_CALL
zext_message_catalog_new(zext_owned_message_catalog_t *this_, const char *text,
                         z_owned_string_t *refusal);

/* How many messages it declares, written to out (zeroed on every error). Z_OK;
 * ZEXT_ERR_NULL for a NULL argument or a dropped catalog. Since revision
 * @abi-revision(one-value-by-its-code). */
ZEXT_API z_result_t ZEXT_CALL
zext_message_catalog_get_len(const zext_loaned_message_catalog_t *this_,
                             size_t *out);

/* The index of the message put on key_expr, of the message of id, and of the
 * node called name. Z_OK; ZEXT_ERR_NOT_FOUND when there is none; Z_EINVAL for
 * text that is not UTF-8; ZEXT_ERR_NULL for a NULL argument. */
ZEXT_API z_result_t ZEXT_CALL
zext_message_catalog_find(const zext_loaned_message_catalog_t *this_,
                          const char *key_expr, size_t *out_index);
ZEXT_API z_result_t ZEXT_CALL
zext_message_catalog_find_id(const zext_loaned_message_catalog_t *this_,
                             uint32_t id, size_t *out_index);
ZEXT_API z_result_t ZEXT_CALL
zext_message_catalog_find_node(const zext_loaned_message_catalog_t *this_,
                               const char *name, size_t *out_node);

/* The entry of message index, written to out (zeroed on every error). Z_OK;
 * Z_EINVAL for no such message; ZEXT_ERR_NULL for a NULL argument. */
ZEXT_API z_result_t ZEXT_CALL
zext_message_catalog_get_entry(const zext_loaned_message_catalog_t *this_,
                               size_t index, zext_message_entry_t *out);

/* Whether node publishes or subscribes to message index, written to out
 * (zeroed on every error): the ZEXT_MESSAGE_PUBLISHES and _SUBSCRIBES bits, 0
 * for neither. Z_OK; Z_EINVAL for no such message or node; ZEXT_ERR_NULL for
 * a NULL argument or a dropped catalog. Since revision
 * @abi-revision(one-value-by-its-code). */
ZEXT_API z_result_t ZEXT_CALL
zext_message_catalog_get_direction(const zext_loaned_message_catalog_t *this_,
                                   size_t index, size_t node,
                                   zext_message_direction_t *out);

/* The start delay every reception supervisor of the deployment is made with,
 * in milliseconds, written to out (zeroed on every error): 0 when the catalog
 * states none. Z_OK; ZEXT_ERR_NULL for a NULL argument or a dropped catalog.
 * Since revision @abi-revision(one-value-by-its-code). */
ZEXT_API z_result_t ZEXT_CALL zext_message_catalog_get_supervision_start_delay(
    const zext_loaned_message_catalog_t *this_, uint32_t *out);

/* With e2e-sender: the sender node protects message index of catalog with,
 * from the message's profile and header values and the node's address, made
 * as options says (NULL: the defaults); the handle zext_e2e_sender_new makes.
 * this_ holds the null state on every error; refusal may be NULL.
 *
 * Z_OK; Z_EINVAL for no such message or node; Z_EINVAL for an unknown
 * rollover; ZEXT_ERR_CONFIG_INVALID_VALUE when the node does not publish the
 * message, the message is not protected or an option is refused, refusal
 * saying why; ZEXT_ERR_SYSTEM_OUT_OF_MEMORY when the heap has no room for the
 * sender or for the reason; ZEXT_ERR_NULL for a NULL catalog or this_. */
#if defined(ZEXT_FEATURE_E2E_SENDER) && ZEXT_FEATURE_E2E_SENDER == 1
ZEXT_API z_result_t ZEXT_CALL zext_e2e_sender_from_catalog(
    zext_owned_e2e_sender_t *this_,
    const zext_loaned_message_catalog_t *catalog, size_t index, size_t node,
    const zext_e2e_sender_options_t *options,
    z_owned_string_t *refusal);
#endif

/* With e2e-receiver: the receiver node judges message index of catalog with,
 * from the message's profile and header values, with one slot per sender the
 * entry lists, bound to its identity, or one stream when it lists none; the
 * handle zext_e2e_receiver_new makes. this_ holds the null state on every
 * error.
 *
 * Z_OK; Z_EINVAL for no such message or node; ZEXT_ERR_UNSUPPORTED for
 * a message that lists senders in a build without e2e-sender-demux;
 * ZEXT_ERR_CONFIG_INVALID_VALUE when the node does not subscribe to the message
 * or it is not protected, refusal saying why; ZEXT_ERR_SYSTEM_OUT_OF_MEMORY
 * when the heap has no room for the receiver or for the reason; ZEXT_ERR_NULL
 * for a NULL catalog or this_. */
#if defined(ZEXT_FEATURE_E2E_RECEIVER) && ZEXT_FEATURE_E2E_RECEIVER == 1
ZEXT_API z_result_t ZEXT_CALL zext_e2e_receiver_from_catalog(
    zext_owned_e2e_receiver_t *this_,
    const zext_loaned_message_catalog_t *catalog, size_t index, size_t node,
    z_owned_string_t *refusal);
#endif

/* With e2e-supervision: how many rows a reception supervisor of node takes
 * for message index (one per sender the entry lists, else one), and the
 * function that adds them to supervisor: the message's period and factor, each
 * row's sender the index of the node that sends the stream (the number
 * zext_stream_supervisor_set_sender_present takes). The stream numbers are
 * written to out_streams in the order of the receiver's slots, and how many
 * to written.
 *
 * Z_OK; ZEXT_ERR_OVERFLOW (-74) when capacity is less than the rows, before any
 * is added; Z_EINVAL for no such message or node;
 * ZEXT_ERR_CONFIG_INVALID_VALUE when the node does not subscribe to the message
 * or its reception is not supervised; ZEXT_ERR_SYSTEM_OUT_OF_MEMORY when the
 * heap has no room to list the rows, none added; the code of
 * zext_stream_supervisor_add when the supervisor refuses a row, the rows
 * before it added and counted in written; ZEXT_ERR_NULL for a NULL argument. */
#if defined(ZEXT_FEATURE_E2E_SUPERVISION) && ZEXT_FEATURE_E2E_SUPERVISION == 1
ZEXT_API z_result_t ZEXT_CALL zext_message_catalog_get_supervision_rows(
    const zext_loaned_message_catalog_t *this_, size_t index, size_t node,
    size_t *out_rows, z_owned_string_t *refusal);
ZEXT_API z_result_t ZEXT_CALL zext_message_catalog_supervise(
    const zext_loaned_message_catalog_t *this_, size_t index, size_t node,
    zext_loaned_stream_supervisor_t *supervisor, uint32_t *out_streams,
    size_t capacity, size_t *written, z_owned_string_t *refusal);
#endif

ZEXT_API const zext_loaned_message_catalog_t *ZEXT_CALL
zext_message_catalog_loan(const zext_owned_message_catalog_t *this_);
ZEXT_API zext_moved_message_catalog_t *ZEXT_CALL
zext_message_catalog_move(zext_owned_message_catalog_t *this_);
ZEXT_API void ZEXT_CALL
zext_message_catalog_drop(zext_moved_message_catalog_t *this_);
ZEXT_API void ZEXT_CALL
zext_internal_message_catalog_null(zext_owned_message_catalog_t *this_);
ZEXT_API bool ZEXT_CALL
zext_internal_message_catalog_check(const zext_owned_message_catalog_t *this_);
#endif /* ZEXT_FEATURE_MESSAGE_CATALOG */

/* ================================================ pointer types of the functions */

typedef z_result_t (ZEXT_CALL *zext_pfn_message_catalog_new_t)(
    zext_owned_message_catalog_t *this_, const char *text,
    z_owned_string_t *refusal);
typedef z_result_t (ZEXT_CALL *zext_pfn_message_catalog_get_len_t)(
    const zext_loaned_message_catalog_t *this_, size_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_message_catalog_find_t)(
    const zext_loaned_message_catalog_t *this_, const char *key_expr,
    size_t *out_index);
typedef z_result_t (ZEXT_CALL *zext_pfn_message_catalog_find_id_t)(
    const zext_loaned_message_catalog_t *this_, uint32_t id, size_t *out_index);
typedef z_result_t (ZEXT_CALL *zext_pfn_message_catalog_find_node_t)(
    const zext_loaned_message_catalog_t *this_, const char *name,
    size_t *out_node);
typedef z_result_t (ZEXT_CALL *zext_pfn_message_catalog_get_entry_t)(
    const zext_loaned_message_catalog_t *this_, size_t index,
    zext_message_entry_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_message_catalog_get_direction_t)(
    const zext_loaned_message_catalog_t *this_, size_t index, size_t node,
    zext_message_direction_t *out);
typedef z_result_t (
    ZEXT_CALL *zext_pfn_message_catalog_get_supervision_start_delay_t)(
    const zext_loaned_message_catalog_t *this_, uint32_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_e2e_sender_from_catalog_t)(
    zext_owned_e2e_sender_t *this_,
    const zext_loaned_message_catalog_t *catalog, size_t index, size_t node,
    const zext_e2e_sender_options_t *options,
    z_owned_string_t *refusal);
typedef z_result_t (ZEXT_CALL *zext_pfn_e2e_receiver_from_catalog_t)(
    zext_owned_e2e_receiver_t *this_,
    const zext_loaned_message_catalog_t *catalog, size_t index, size_t node,
    z_owned_string_t *refusal);
typedef z_result_t (ZEXT_CALL *zext_pfn_message_catalog_get_supervision_rows_t)(
    const zext_loaned_message_catalog_t *this_, size_t index, size_t node,
    size_t *out_rows, z_owned_string_t *refusal);
typedef z_result_t (ZEXT_CALL *zext_pfn_message_catalog_supervise_t)(
    const zext_loaned_message_catalog_t *this_, size_t index, size_t node,
    zext_loaned_stream_supervisor_t *supervisor, uint32_t *out_streams,
    size_t capacity, size_t *written, z_owned_string_t *refusal);
typedef const zext_loaned_message_catalog_t *(
    ZEXT_CALL *zext_pfn_message_catalog_loan_t)(
    const zext_owned_message_catalog_t *this_);
typedef zext_moved_message_catalog_t *(
    ZEXT_CALL *zext_pfn_message_catalog_move_t)(
    zext_owned_message_catalog_t *this_);
typedef void (ZEXT_CALL *zext_pfn_message_catalog_drop_t)(
    zext_moved_message_catalog_t *this_);
typedef void (ZEXT_CALL *zext_pfn_internal_message_catalog_null_t)(
    zext_owned_message_catalog_t *this_);
typedef bool (ZEXT_CALL *zext_pfn_internal_message_catalog_check_t)(
    const zext_owned_message_catalog_t *this_);

#ifdef __cplusplus
}
#endif

#endif /* INCLUDE_ZEXT_CATALOG_H */