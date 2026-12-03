/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * zext/publication.h -- how a write is made and what it states: segmented
 * sending, a put's bounded retry, publication options, a live publisher's
 * settings, a locality's reach and an encoding's parts.
 *
 * Part of zext.h, whose opening comment states the rules every declaration
 * here follows; a program includes zext.h after zenoh-pico.h.
 */

#ifndef INCLUDE_ZEXT_PUBLICATION_H
#define INCLUDE_ZEXT_PUBLICATION_H

#include "api.h"
#include "errors.h"

#ifdef __cplusplus
extern "C" {
#endif

/* The sending side of a declared segment profile: one message of the program's
 * own cut into pieces, each an ordinary sample on the message's key whose
 * payload is a header the profile describes (where the chunk sits, how large
 * the whole is, which transfer it belongs to, a check value) and the chunk.
 * Part of the unstable surface, and present only in a build with the
 * segment-sender capability. The pieces are written by the same field layout
 * and CRC rule a reader of that profile joins them by.
 *
 * WHO WRITES WHICH FIELD. A field with "equals" holds that value; the transfer
 * field is the sender's number; the total and offset fields are the message's
 * length and where each chunk starts; the crc field is the CRC the profile's
 * "cover" list describes. Every other field is the program's, stated once in
 * values_json as a JSON object keyed by field name ({"origin": 4660}, or
 * "0x1234" as a string). Leaving one out, or stating one the profile or the
 * mechanism writes, is refused.
 *
 * THE TRANSFER NUMBER. The first message carries first_transfer, each after it
 * the next value. A message refused before any piece consumes no number; a
 * message whose first piece went out has used its number, even when a later
 * piece did not. After the largest value the field holds the next message is
 * refused, unless the sender restarts, which goes back to first_transfer.
 *
 * OWNERSHIP. A sender is owned by the program from zext_segment_sender_new
 * until zext_segment_sender_drop, which leaves the null state; a second drop
 * does nothing. The doors that use it take the loan, but for
 * zext_segment_sender_set_next, which changes the number the next message
 * carries and takes the mutable loan (zext_segment_sender_loan_mut). A refusal
 * string, when one is written, is the program's to drop with z_string_drop.
 *
 * THREADS. One sender may be called from several threads: a message's pieces
 * are written and handed on under one lock, so two messages on one sender never
 * interleave. A split callback runs on the calling thread, inside that lock, so
 * it must not call its own sender. */

typedef uint8_t zext_segment_rollover_t;
/* refuse the next message */
#define ZEXT_SEGMENT_ROLLOVER_REFUSE ((zext_segment_rollover_t)0)
/* go back to first_transfer */
#define ZEXT_SEGMENT_ROLLOVER_RESTART ((zext_segment_rollover_t)1)

typedef struct zext_owned_segment_sender_t {
  void *_handle;
} zext_owned_segment_sender_t;
typedef struct zext_loaned_segment_sender_t {
  void *_handle;
} zext_loaned_segment_sender_t;
typedef struct zext_moved_segment_sender_t {
  zext_owned_segment_sender_t _this;
} zext_moved_segment_sender_t;

/* How far one put or split went. */
typedef struct zext_segment_result_t {
  size_t struct_size; /* sizeof this struct, set by the program */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  uint64_t transfer; /* the number the pieces carried; 0 when refused */
  size_t pieces;     /* how many pieces the message was cut into; 0 when
                        refused */
  size_t sent;       /* how many pieces went out */
} zext_segment_result_t;

/* The options of a put. timestamp is a const z_timestamp_t *, BORROWED for the
 * call, that every piece carries; NULL for none. */
typedef struct zext_segment_put_options_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  const void *timestamp;
} zext_segment_put_options_t;

/* What a split hands each piece to, with the context the split was given
 * last (rule C1: a visitor's context comes last). piece is valid only during
 * the call. Anything but Z_OK stops the split, which returns it. */
typedef z_result_t ZEXT_CALL
zext_segment_piece_fn(const uint8_t *piece, size_t len, void *context);

/* A sender for the profile profile_json describes, with the program's fields in
 * values_json, whose first message carries first_transfer. this_ holds the null
 * state on every error. refusal may be NULL; when it is not, it holds the null
 * state on success and, on ZEXT_ERR_CONFIG_INVALID_VALUE (-89), the reason,
 * beginning "profile" or "values" and naming the place.
 *
 * Z_OK; ZEXT_ERR_NULL for a NULL this_, profile_json or values_json; Z_EINVAL
 * (-75) for text that is not UTF-8 or an unknown rollover;
 * ZEXT_ERR_CONFIG_INVALID_VALUE (-89) for a profile or values text that is
 * refused. */
#if defined(WZ_FEATURE_SEGMENT_SENDER) && WZ_FEATURE_SEGMENT_SENDER == 1
ZEXT_API z_result_t ZEXT_CALL zext_segment_sender_new(
    zext_owned_segment_sender_t *this_, const char *profile_json,
    const char *values_json, uint64_t first_transfer,
    zext_segment_rollover_t rollover, z_owned_string_t *refusal);

/* Fill in the default put options: no timestamp. */
ZEXT_API void ZEXT_CALL
zext_segment_put_options_default(zext_segment_put_options_t *this_);

/* Cut message into chunks of chunk_bytes and put each piece on publisher, in
 * order (options may be NULL). result and refusal may be NULL.
 *
 * Z_OK when every piece was put; Z_EINVAL (-75) when the message was refused
 * before any piece (empty, longer than the profile admits, a chunk size of 0, a
 * value that does not fit its field, the number spent), refusal saying why and
 * no number used; the failing put's code, after result->sent pieces, when one
 * failed (the number is used); ZEXT_ERR_NULL for a NULL or dropped sender, a NULL
 * publisher, or a NULL message with a length. */
ZEXT_API z_result_t ZEXT_CALL zext_segment_sender_put(
    const zext_loaned_segment_sender_t *this_,
    const z_loaned_publisher_t *publisher, const uint8_t *message, size_t len,
    size_t chunk_bytes, const zext_segment_put_options_t *options,
    zext_segment_result_t *result, z_owned_string_t *refusal);

/* As zext_segment_sender_put, but each piece, header and chunk, is handed to
 * emit with context instead of put: for a program that sends the pieces some
 * other way, as the replies of a query for instance. Returns what emit returned
 * when it stopped the split; ZEXT_ERR_NULL for a NULL emit. */
ZEXT_API z_result_t ZEXT_CALL zext_segment_sender_split(
    const zext_loaned_segment_sender_t *this_, const uint8_t *message,
    size_t len, size_t chunk_bytes, zext_segment_piece_fn *emit, void *context,
    zext_segment_result_t *result, z_owned_string_t *refusal);

/* The number the next message carries. false, and nothing written, when the
 * largest was sent and the sender does not restart, or for a NULL argument or
 * a dropped sender. */
ZEXT_API bool ZEXT_CALL
zext_segment_sender_get_next(const zext_loaned_segment_sender_t *this_,
                             uint64_t *out);

/* Make value the number the next message carries. A value past the transfer
 * field's width is refused by the next message, as a first number is. Z_OK;
 * ZEXT_ERR_NULL for a NULL or dropped sender. */
ZEXT_API z_result_t ZEXT_CALL zext_segment_sender_set_next(
    zext_loaned_segment_sender_t *this_, uint64_t value);

ZEXT_API const zext_loaned_segment_sender_t *ZEXT_CALL
zext_segment_sender_loan(const zext_owned_segment_sender_t *this_);
ZEXT_API zext_loaned_segment_sender_t *ZEXT_CALL
zext_segment_sender_loan_mut(zext_owned_segment_sender_t *this_);
ZEXT_API zext_moved_segment_sender_t *ZEXT_CALL
zext_segment_sender_move(zext_owned_segment_sender_t *this_);
ZEXT_API void ZEXT_CALL
zext_segment_sender_drop(zext_moved_segment_sender_t *this_);
ZEXT_API void ZEXT_CALL
zext_internal_segment_sender_null(zext_owned_segment_sender_t *this_);
ZEXT_API bool ZEXT_CALL
zext_internal_segment_sender_check(const zext_owned_segment_sender_t *this_);
#endif /* WZ_FEATURE_SEGMENT_SENDER */

/* ---- A put's bounded retry for links with no room (publish-retry) ------- */

/* A bounded retry of a put or a delete that no link has room for (policy
 * publisher-admission-retry). Sized as every zext struct the library reads:
 * struct_size first, set by the program to sizeof(zext_admission_retry_t); a
 * struct_size under it is Z_EINVAL, and a longer struct is taken only while
 * every byte past this library's is zero, else ZEXT_ERR_UNSUPPORTED. Every
 * member is required, so the struct has no default door. Part of the unstable
 * surface, and present only in a build with the publish-retry capability. */
typedef struct zext_admission_retry_t {
  size_t struct_size;
  uint32_t attempts; /* further passes after the first, 1..255 */
  uint32_t delay_ms; /* wait before each further pass, 1..65535 */
} zext_admission_retry_t;

/* The upstream z_put and z_delete, made with the retry retry states: the
 * frame is offered to the links without waiting for room, and when none took
 * it the call waits delay_ms and offers it again to the links that had none,
 * up to attempts further passes. A put that found no room on its last pass
 * reached no link and answers Z_OK, as a congestion drop does. A NULL retry
 * states none, and the call is its upstream twin's.
 *
 * The payload and the options' moved values are consumed on every path, as
 * the upstream call consumes them; each refusal sends nothing. In this order:
 * the struct's size rule, and Z_EINVAL for a member zero or past its
 * range; ZEXT_ERR_NULL for a NULL session; ZEXT_ERR_POLICY_OFF while
 * publisher-admission-retry is off, as the session's open resolved it;
 * ZEXT_ERR_UNSUPPORTED when the session's engine cannot carry a retry out.
 * Otherwise what the upstream call answers.
 *
 * A put that would leave as a chain of fragments longer than a link's queue
 * is one no send that does not wait begins, so a retry could reach that link
 * only by waiting for room: the link is refused the put, nothing is sent on
 * it, and the call answers ZEXT_ERR_UNSUPPORTED; a link offered the put
 * earlier in the same pass keeps what it took. A chain the queue holds whole
 * is offered as a frame is. */
#if defined(WZ_FEATURE_PUBLISH_RETRY) && WZ_FEATURE_PUBLISH_RETRY == 1
ZEXT_API z_result_t ZEXT_CALL
zext_put_with_retry(const z_loaned_session_t *session,
                    const z_loaned_keyexpr_t *keyexpr, z_moved_bytes_t *payload,
                    const z_put_options_t *options,
                    const zext_admission_retry_t *retry);
ZEXT_API z_result_t ZEXT_CALL zext_delete_with_retry(
    const z_loaned_session_t *session, const z_loaned_keyexpr_t *keyexpr,
    const z_delete_options_t *options, const zext_admission_retry_t *retry);

/* The upstream z_publisher_put and z_publisher_delete, made with the retry
 * retry states, as zext_put_with_retry makes a put. The publisher keeps, from
 * its declaration, whether its session's publisher-admission-retry is on,
 * which stands for the session's life. In this order: the struct's size rule
 * and Z_EINVAL for a member out of range; ZEXT_ERR_NULL for a NULL
 * publisher; ZEXT_ERR_POLICY_OFF while the publisher's session has the
 * policy off; ZEXT_ERR_UNSUPPORTED when its engine cannot carry a retry out.
 * The payload is consumed on every path, and the options' moved values as the
 * upstream call consumes them; each refusal sends nothing. A NULL retry
 * states none, and the call is its upstream twin's. */
ZEXT_API z_result_t ZEXT_CALL
zext_publisher_put_with_retry(const z_loaned_publisher_t *publisher,
                              z_moved_bytes_t *payload,
                              const z_publisher_put_options_t *options,
                              const zext_admission_retry_t *retry);
ZEXT_API z_result_t ZEXT_CALL
zext_publisher_delete_with_retry(const z_loaned_publisher_t *publisher,
                                 const z_publisher_delete_options_t *options,
                                 const zext_admission_retry_t *retry);
#endif

/* ================================================ a locality, an encoding
 *
 * Doors that read a value of the drop-in API apart from any session. Part of
 * the unstable surface; each is in a build with its capability, off by
 * default. */

/* ---- A locality's reach (locality-check) --------------------------------- */

/* zenoh-pico's two predicates of a locality, which its library keeps to
 * itself: whether locality admits the session's own traffic, and whether it
 * admits the traffic of other sessions. A value zenoh-pico does not name
 * admits both, as its predicates' default arms do. */
#if defined(WZ_FEATURE_LOCALITY_CHECK) && WZ_FEATURE_LOCALITY_CHECK == 1
ZEXT_API bool ZEXT_CALL zext_locality_allows_local(z_locality_t locality);
ZEXT_API bool ZEXT_CALL zext_locality_allows_remote(z_locality_t locality);
#endif

/* ---- An encoding's parts (encoding-parts) -------------------------------- */

/* An encoding read as its id, the id's text and its schema, apart and where
 * they lie, so a program without a heap reads it (z_encoding_to_string
 * allocates a string). Nothing is copied: mime is the library's static table,
 * not NUL-terminated, and NULL for an id the table does not name; schema lies
 * in the encoding and is valid while the encoding is, NULL for none (an empty
 * schema is none). A struct the library writes, under the SIZED STRUCTS rule;
 * its base is the whole struct as declared here. */
typedef struct zext_encoding_parts_t {
  size_t struct_size;   /* set by the program */
  uint16_t id;          /* the encoding's id */
  uint8_t reserved[6];  /* written zero */
  const char *mime;     /* the id's text, static; NULL for an id not in it */
  size_t mime_len;
  const uint8_t *schema; /* the schema, in the encoding; NULL for none */
  size_t schema_len;
} zext_encoding_parts_t;

/* The parts of encoding, in out. A NULL encoding reads as the default it is
 * taken for, zenoh/bytes with no schema. Z_OK; ZEXT_ERR_NULL for a NULL out;
 * Z_EINVAL for a struct_size short of the struct, nothing written. */
#if defined(WZ_FEATURE_ENCODING_PARTS) && WZ_FEATURE_ENCODING_PARTS == 1
ZEXT_API z_result_t ZEXT_CALL
zext_encoding_get_parts(const z_loaned_encoding_t *encoding,
                        zext_encoding_parts_t *out);
#endif

/* ================================================ what a write states
 *
 * A write's own QoS, an attachment on a delete, the one node it goes to and
 * what became of it, beside the upstream options of z_put, z_delete,
 * z_publisher_put and z_publisher_delete. Part of the unstable surface; in a
 * build with the publication-options capability, off by default. */

/* What became of a write. */
typedef uint8_t zext_send_outcome_t;
/* Handed to the links it may reach (and the session's own subscribers). */
#define ZEXT_SEND_SENT ((zext_send_outcome_t)0)
/* Its publisher's write filter held it back, nothing matching it; Z_OK. */
#define ZEXT_SEND_HELD_BACK ((zext_send_outcome_t)1)
/* Addressed to a node no established link reached when the write was made;
 * nothing sent, Z_OK. */
#define ZEXT_SEND_NO_ROUTE ((zext_send_outcome_t)2)
/* Dropped for congestion, as the code says. */
#define ZEXT_SEND_DROPPED ((zext_send_outcome_t)3)
/* Refused, as the code says; nothing sent. */
#define ZEXT_SEND_REFUSED ((zext_send_outcome_t)4)

/* The bits of zext_publication_options_t::qos_stated, each naming a member
 * the write states. */
#define ZEXT_QOS_CONGESTION_CONTROL ((uint32_t)1u << 0)
#define ZEXT_QOS_PRIORITY ((uint32_t)1u << 1)
#define ZEXT_QOS_EXPRESS ((uint32_t)1u << 2)
#define ZEXT_QOS_RELIABILITY ((uint32_t)1u << 3)

/* What became of one write, written before the door returns. A struct the
 * library writes, under the SIZED STRUCTS rule; its base is the whole struct
 * as declared here. reserved is written zero. */
typedef struct zext_send_report_t {
  size_t struct_size;          /* set by the program */
  zext_send_outcome_t outcome;
  uint8_t reserved[7];
} zext_send_report_t;

/* What a write states beside its upstream options. A struct the library
 * reads, under the SIZED STRUCTS rule; its base is the whole struct as
 * declared here, and every member's zero is its absent value. The QoS members
 * hold the values of zenoh-pico's enums in one byte each; a stated value the
 * enum does not name is Z_EINVAL, a qos_stated bit this library does not name
 * ZEXT_ERR_UNSUPPORTED. The attachment is spent whenever the struct is read,
 * whatever the door answers; a struct short of its base is not read. */
typedef struct zext_publication_options_t {
  size_t struct_size;                 /* set by the program */
  uint32_t qos_stated;                /* ZEXT_QOS_* of the members it states */
  uint8_t congestion_control;         /* a z_congestion_control_t value */
  uint8_t priority;                   /* a z_priority_t value, 1 to 7 */
  uint8_t reliability;                /* a z_reliability_t value */
  bool is_express;
  z_moved_bytes_t *attachment;        /* NULL for none */
  const z_id_t *destination;          /* borrowed; NULL for every node */
  zext_send_report_t *report;         /* NULL for none */
} zext_publication_options_t;

#if defined(WZ_FEATURE_PUBLICATION_OPTIONS) && WZ_FEATURE_PUBLICATION_OPTIONS == 1
/* Nothing stated, written no further than struct_size, which is kept. */
ZEXT_API void ZEXT_CALL
zext_publication_options_default(zext_publication_options_t *options);

/* Each door is its upstream twin when publication is NULL. Otherwise the
 * stated QoS is laid over the write's for this write alone (a publisher keeps
 * its own); the attachment is the write's (on a put, Z_EINVAL when its options
 * carry one too, both spent, nothing sent); a destination sends the write to
 * that node alone, on the one link that reaches it, to no multicast group and
 * to no subscriber of the session, admitted by the session's
 * targeted-publication policy (ZEXT_ERR_POLICY_OFF while it is off;
 * Z_EINVAL for an all-zero id; ZEXT_ERR_UNSUPPORTED on a publisher's
 * write, whose reach is fixed when it is declared: zext_declare_publisher
 * below, or zext_put for a write of its own). The report is written last, on
 * every path that read the struct; a short report is Z_EINVAL, nothing sent. */
ZEXT_API z_result_t ZEXT_CALL
zext_put(const z_loaned_session_t *session, const z_loaned_keyexpr_t *keyexpr,
         z_moved_bytes_t *payload, const z_put_options_t *options,
         const zext_publication_options_t *publication);
ZEXT_API z_result_t ZEXT_CALL
zext_delete(const z_loaned_session_t *session,
            const z_loaned_keyexpr_t *keyexpr,
            const z_delete_options_t *options,
            const zext_publication_options_t *publication);
ZEXT_API z_result_t ZEXT_CALL
zext_publisher_put(const z_loaned_publisher_t *publisher,
                   z_moved_bytes_t *payload,
                   const z_publisher_put_options_t *options,
                   const zext_publication_options_t *publication);
ZEXT_API z_result_t ZEXT_CALL
zext_publisher_delete(const z_loaned_publisher_t *publisher,
                      const z_publisher_delete_options_t *options,
                      const zext_publication_options_t *publication);
#endif

/* What a publisher's declaration states beside its upstream options: its
 * properties for its life, which no change of its settings moves. A struct
 * the library reads, under the SIZED STRUCTS rule; its base is the whole
 * struct as declared here, and every member's zero is its absent value. */
typedef struct zext_publisher_declare_options_t {
  size_t struct_size;                 /* set by the program */
  const z_id_t *destination;          /* borrowed; NULL for every node */
} zext_publisher_declare_options_t;

#if defined(WZ_FEATURE_PUBLICATION_OPTIONS) && WZ_FEATURE_PUBLICATION_OPTIONS == 1
/* Nothing stated, written no further than struct_size, which is kept. */
ZEXT_API void ZEXT_CALL zext_publisher_declare_options_default(
    zext_publisher_declare_options_t *options);

/* z_declare_publisher when declaration is NULL or states no destination.
 * A destination makes every put and delete of the publisher go to that node
 * alone, on the one link that reaches it, to no multicast group and to no
 * subscriber of the session; its write filter and its matching listeners
 * count that node's subscribers alone, and its allowed_destination reads
 * back as Z_LOCALITY_REMOTE (Z_EINVAL for options declaring it
 * Z_LOCALITY_SESSION_LOCAL). Admitted by the session's targeted-publication
 * policy: ZEXT_ERR_POLICY_OFF while it is off; Z_EINVAL for an all-zero
 * id; ZEXT_ERR_UNSUPPORTED from an engine that addresses no publisher. The
 * options' moved encoding is consumed on every path once publisher is a
 * valid out-parameter, and a refused declaration leaves publisher null. */
ZEXT_API z_result_t ZEXT_CALL zext_declare_publisher(
    const z_loaned_session_t *session, z_owned_publisher_t *publisher,
    const z_loaned_keyexpr_t *keyexpr, const z_publisher_options_t *options,
    const zext_publisher_declare_options_t *declaration);
#endif

/* ================================================ a live publisher's settings
 *
 * The QoS a publisher sends with, read back and changed for its next writes,
 * and the encoding it was declared with, read as its parts. Part of the
 * unstable surface; in a build with the publisher-settings capability, off by
 * default. */

/* The bit of zext_publisher_settings_t::stated naming allowed_destination;
 * the others are the ZEXT_QOS_* bits above. */
#define ZEXT_QOS_DESTINATION ((uint32_t)1u << 4)

/* A publisher's settings. A struct the library writes and reads, under the
 * SIZED STRUCTS rule; its base is the whole struct as declared here. The
 * members hold the values of zenoh-pico's enums in one byte each; reserved is
 * zero. */
typedef struct zext_publisher_settings_t {
  size_t struct_size;            /* set by the program */
  uint32_t stated;               /* ZEXT_QOS_* of the members it holds */
  uint8_t congestion_control;    /* a z_congestion_control_t value */
  uint8_t priority;              /* a z_priority_t value, 1 to 7 */
  uint8_t reliability;           /* a z_reliability_t value */
  bool is_express;
  uint8_t allowed_destination;   /* a z_locality_t value */
  uint8_t reserved[7];
} zext_publisher_settings_t;

#if defined(WZ_FEATURE_PUBLISHER_SETTINGS) && WZ_FEATURE_PUBLISHER_SETTINGS == 1
/* Writes every member, stated naming them all. Z_OK; ZEXT_ERR_NULL for a NULL
 * publisher or out; Z_EINVAL for a struct_size short of the struct. */
ZEXT_API z_result_t ZEXT_CALL
zext_publisher_get_settings(const z_loaned_publisher_t *publisher,
                            zext_publisher_settings_t *out);
/* Changes the members stated names, from the publisher's next write on; a
 * write in flight on another thread is sent wholly with the settings before
 * or wholly with those after. allowed_destination is taken only as the one
 * the publisher has (ZEXT_ERR_UNSUPPORTED otherwise: its write filter and its
 * matching listeners count the reach it was declared with), so the settings
 * read back are taken whole. Refused, nothing changes: ZEXT_ERR_NULL for a NULL
 * argument; Z_EINVAL for a short struct or a value the enum does not name;
 * ZEXT_ERR_UNSUPPORTED for a stated bit, a reserved byte or a byte past the
 * struct this library does not have. */
ZEXT_API z_result_t ZEXT_CALL
zext_publisher_set_settings(const z_loaned_publisher_t *publisher,
                            const zext_publisher_settings_t *settings);
/* Writes the encoding the publisher was declared with as
 * zext_encoding_get_parts writes one, its schema valid while the publisher
 * stands. ZEXT_ERR_NOT_FOUND for a publisher declared with none, nothing
 * written. */
ZEXT_API z_result_t ZEXT_CALL
zext_publisher_get_encoding(const z_loaned_publisher_t *publisher,
                            zext_encoding_parts_t *out);
#endif

/* ================================================ pointer types of the doors (rule D1) */

typedef z_result_t (ZEXT_CALL *zext_pfn_segment_sender_new_t)(
    zext_owned_segment_sender_t *this_, const char *profile_json,
    const char *values_json, uint64_t first_transfer,
    zext_segment_rollover_t rollover, z_owned_string_t *refusal);
typedef void (ZEXT_CALL *zext_pfn_segment_put_options_default_t)(
    zext_segment_put_options_t *this_);
typedef z_result_t (ZEXT_CALL *zext_pfn_segment_sender_put_t)(
    const zext_loaned_segment_sender_t *this_,
    const z_loaned_publisher_t *publisher, const uint8_t *message, size_t len,
    size_t chunk_bytes, const zext_segment_put_options_t *options,
    zext_segment_result_t *result, z_owned_string_t *refusal);
typedef z_result_t (ZEXT_CALL *zext_pfn_segment_sender_split_t)(
    const zext_loaned_segment_sender_t *this_, const uint8_t *message,
    size_t len, size_t chunk_bytes, zext_segment_piece_fn *emit, void *context,
    zext_segment_result_t *result, z_owned_string_t *refusal);
typedef bool (ZEXT_CALL *zext_pfn_segment_sender_get_next_t)(
    const zext_loaned_segment_sender_t *this_, uint64_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_segment_sender_set_next_t)(
    zext_loaned_segment_sender_t *this_, uint64_t value);
typedef const zext_loaned_segment_sender_t *(
    ZEXT_CALL *zext_pfn_segment_sender_loan_t)(
    const zext_owned_segment_sender_t *this_);
typedef zext_loaned_segment_sender_t *(
    ZEXT_CALL *zext_pfn_segment_sender_loan_mut_t)(
    zext_owned_segment_sender_t *this_);
typedef zext_moved_segment_sender_t *(
    ZEXT_CALL *zext_pfn_segment_sender_move_t)(
    zext_owned_segment_sender_t *this_);
typedef void (ZEXT_CALL *zext_pfn_segment_sender_drop_t)(
    zext_moved_segment_sender_t *this_);
typedef void (ZEXT_CALL *zext_pfn_internal_segment_sender_null_t)(
    zext_owned_segment_sender_t *this_);
typedef bool (ZEXT_CALL *zext_pfn_internal_segment_sender_check_t)(
    const zext_owned_segment_sender_t *this_);
typedef z_result_t (ZEXT_CALL *zext_pfn_put_with_retry_t)(
    const z_loaned_session_t *session, const z_loaned_keyexpr_t *keyexpr,
    z_moved_bytes_t *payload, const z_put_options_t *options,
    const zext_admission_retry_t *retry);
typedef z_result_t (ZEXT_CALL *zext_pfn_delete_with_retry_t)(
    const z_loaned_session_t *session, const z_loaned_keyexpr_t *keyexpr,
    const z_delete_options_t *options, const zext_admission_retry_t *retry);
typedef z_result_t (ZEXT_CALL *zext_pfn_publisher_put_with_retry_t)(
    const z_loaned_publisher_t *publisher, z_moved_bytes_t *payload,
    const z_publisher_put_options_t *options,
    const zext_admission_retry_t *retry);
typedef z_result_t (ZEXT_CALL *zext_pfn_publisher_delete_with_retry_t)(
    const z_loaned_publisher_t *publisher,
    const z_publisher_delete_options_t *options,
    const zext_admission_retry_t *retry);
typedef bool (ZEXT_CALL *zext_pfn_locality_allows_local_t)(
    z_locality_t locality);
typedef bool (ZEXT_CALL *zext_pfn_locality_allows_remote_t)(
    z_locality_t locality);
typedef z_result_t (ZEXT_CALL *zext_pfn_encoding_get_parts_t)(
    const z_loaned_encoding_t *encoding, zext_encoding_parts_t *out);
typedef void (ZEXT_CALL *zext_pfn_publication_options_default_t)(
    zext_publication_options_t *options);
typedef z_result_t (ZEXT_CALL *zext_pfn_put_t)(
    const z_loaned_session_t *session, const z_loaned_keyexpr_t *keyexpr,
    z_moved_bytes_t *payload, const z_put_options_t *options,
    const zext_publication_options_t *publication);
typedef z_result_t (ZEXT_CALL *zext_pfn_delete_t)(
    const z_loaned_session_t *session, const z_loaned_keyexpr_t *keyexpr,
    const z_delete_options_t *options,
    const zext_publication_options_t *publication);
typedef z_result_t (ZEXT_CALL *zext_pfn_publisher_put_t)(
    const z_loaned_publisher_t *publisher, z_moved_bytes_t *payload,
    const z_publisher_put_options_t *options,
    const zext_publication_options_t *publication);
typedef z_result_t (ZEXT_CALL *zext_pfn_publisher_delete_t)(
    const z_loaned_publisher_t *publisher,
    const z_publisher_delete_options_t *options,
    const zext_publication_options_t *publication);
typedef void (ZEXT_CALL *zext_pfn_publisher_declare_options_default_t)(
    zext_publisher_declare_options_t *options);
typedef z_result_t (ZEXT_CALL *zext_pfn_declare_publisher_t)(
    const z_loaned_session_t *session, z_owned_publisher_t *publisher,
    const z_loaned_keyexpr_t *keyexpr, const z_publisher_options_t *options,
    const zext_publisher_declare_options_t *declaration);
typedef z_result_t (ZEXT_CALL *zext_pfn_publisher_get_settings_t)(
    const z_loaned_publisher_t *publisher, zext_publisher_settings_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_publisher_set_settings_t)(
    const z_loaned_publisher_t *publisher,
    const zext_publisher_settings_t *settings);
typedef z_result_t (ZEXT_CALL *zext_pfn_publisher_get_encoding_t)(
    const z_loaned_publisher_t *publisher, zext_encoding_parts_t *out);

#ifdef __cplusplus
}
#endif

#endif /* INCLUDE_ZEXT_PUBLICATION_H */