/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * zext/publication.h -- how a write is made and what it states: segmented
 * sending, the options of a write and of a publisher's declaration (a QoS,
 * links, a bounded retry, a destination, an attachment, a report), a live
 * publisher's settings, a locality's reach, an encoding's parts and a wait for
 * what a session was given to send.
 *
 * Part of zext.h, whose opening comment states the rules every declaration
 * here follows; a program includes zext.h after zenoh-pico.h.
 */

#ifndef INCLUDE_ZEXT_PUBLICATION_H
#define INCLUDE_ZEXT_PUBLICATION_H

#include "api.h"
#include "errors.h"
#include "links.h"

#ifdef __cplusplus
extern "C" {
#endif

/* The sending side of a declared segment profile: one message of the program's
 * own cut into pieces, each an ordinary sample on the message's key whose
 * payload is a header the profile describes (where the chunk sits, how large
 * the whole is, which transfer it belongs to, a check value) and the chunk.
 * Requires: segment-sender. Stable.
 * The pieces are written by the same field layout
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
 * does nothing. The functions that use it take the loan, but for
 * zext_segment_sender_set_next, which changes the number the next message
 * carries and takes the mutable loan (zext_segment_sender_loan_mut). A refusal
 * string, when one is written, is the program's to drop with z_string_drop.
 *
 * THREADS. One sender may be called from several threads: a message's pieces
 * are written and handed on under one lock, so two messages on one sender never
 * interleave. A split callback runs on the calling thread, inside that lock, so
 * it must not call its own sender.
 * @arm(single-threaded)
 * A call of a session's functions on another thread meanwhile, another
 * sender's put among them, is a second call at once (session.h).
 * @arm-end
 */

/* What a sender does after the largest transfer number (THE TRANSFER NUMBER,
 * above). */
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

/* The options of a put. timestamp, BORROWED for the call, is what every piece
 * carries; NULL for none. Its type names what it points to since revision
 * @abi-revision(segment-timestamp-typed); it was a const void *. */
typedef struct zext_segment_put_options_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  const z_timestamp_t *timestamp;
} zext_segment_put_options_t;

/* What a split hands each piece to, with the context the split was given
 * last, where a visitor's context always comes. piece is valid only during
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
 * refused; ZEXT_ERR_SYSTEM_OUT_OF_MEMORY, refusal left null, when the heap has
 * no room for the sender. */
#if defined(ZEXT_FEATURE_SEGMENT_SENDER) && ZEXT_FEATURE_SEGMENT_SENDER == 1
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
 * publisher, or a NULL message with a length.
 *
 * A piece one peer took and another missed (ZEXT_SEND_PARTIAL) does not stop the
 * message, which the peers that took it join from every piece: the code of the
 * first such piece is answered once every piece was put, result->sent equal to
 * result->pieces. A link counts each piece it had no room for once in
 * messages_lost_this_life. */
ZEXT_API z_result_t ZEXT_CALL zext_segment_sender_put(
    const zext_loaned_segment_sender_t *this_,
    const z_loaned_publisher_t *publisher, const uint8_t *message, size_t len,
    size_t chunk_bytes, const zext_segment_put_options_t *options,
    zext_segment_result_t *result, z_owned_string_t *refusal);

/* As zext_segment_sender_put, but each piece, header and chunk, is handed to
 * emit with context instead of put: for a program that sends the pieces some
 * other way, as the replies of a query for instance. Returns what emit returned
 * when it stopped the split; ZEXT_ERR_SYSTEM_OUT_OF_MEMORY, after result->sent
 * pieces, when a library has no room to join the next piece (the number is
 * used); ZEXT_ERR_NULL for a NULL emit. */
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
#endif /* ZEXT_FEATURE_SEGMENT_SENDER */

/* ================================================ a locality, an encoding
 *
 * Functions that read a value of the drop-in API apart from any session.
 * Stable; each is in a build with its capability, off by default. */

/* ---- A locality's reach (locality-check) --------------------------------- */

/* zenoh-pico's two predicates of a locality, which its library keeps to
 * itself: whether locality admits the session's own traffic, and whether it
 * admits the traffic of other sessions. A value zenoh-pico does not name
 * admits both, as its predicates' default arms do.
 *
 * zext_locality_is_valid: whether locality is one of the three values
 * zenoh-pico names (Z_LOCALITY_ANY, Z_LOCALITY_SESSION_LOCAL,
 * Z_LOCALITY_REMOTE), which the two predicates cannot tell from an unnamed
 * value. Since revision @abi-revision(locality-is-valid). */
#if defined(ZEXT_FEATURE_LOCALITY_CHECK) && ZEXT_FEATURE_LOCALITY_CHECK == 1
ZEXT_API bool ZEXT_CALL zext_locality_allows_local(z_locality_t locality);
ZEXT_API bool ZEXT_CALL zext_locality_allows_remote(z_locality_t locality);
ZEXT_API bool ZEXT_CALL zext_locality_is_valid(z_locality_t locality);
#endif

/* ---- An encoding's parts (encoding-parts) -------------------------------- */

/* An encoding read as its id, the id's text and its schema, apart and where
 * they lie, so a program without a heap reads it (z_encoding_to_string
 * allocates a string). Nothing is copied: mime is the library's static table,
 * mime_len bytes, and NULL for an id the table does not name; schema lies
 * in the encoding and is valid while the encoding lies where it was read (a
 * short one lies in the z_owned_encoding_t itself, so a move of it takes the
 * bytes along) and is not written, NULL for none (an empty schema is none). A
 * struct the library writes, under the SIZED STRUCTS rule;
 * its base ends at schema_len.
 *
 * text_mime and text_schema read the encoding as the text it was made from:
 * zenoh-pico makes a text whose MIME its table does not name the default id
 * (zenoh/bytes) with the whole text for its schema, so for the default id
 * with a schema they are that schema split at its first ';' (the bytes
 * before it, NULL when none; the bytes after it, NULL when none), and for
 * every other encoding they are mime and schema again. Both point where mime
 * and schema point, nothing copied. A default id whose schema was set apart
 * reads the same way, as zenoh-pico holds the two alike. Since revision
 * @abi-revision(encoding-text-parts): a program built before them hands a
 * struct that ends at schema_len, written no further. */
typedef struct zext_encoding_parts_t {
  size_t struct_size;   /* set by the program */
  uint16_t id;          /* the encoding's id */
  uint8_t reserved[6];  /* written zero */
  const char *mime;     /* the id's text, static; NULL for an id not in it */
  size_t mime_len;
  const uint8_t *schema; /* the schema, in the encoding; NULL for none */
  size_t schema_len;
  const char *text_mime; /* the MIME of the text it was made from */
  size_t text_mime_len;
  const uint8_t *text_schema; /* that text's schema; NULL for none */
  size_t text_schema_len;
} zext_encoding_parts_t;

/* The parts of encoding, in out. A NULL encoding reads as the default it is
 * taken for, zenoh/bytes with no schema. Z_OK; ZEXT_ERR_NULL for a NULL out;
 * Z_EINVAL for a struct_size short of the base, and for a schema a held
 * sample or a cached reply lends in pieces, which lies in no one place
 * (z_encoding_to_string joins it), nothing written. */
#if defined(ZEXT_FEATURE_ENCODING_PARTS) && ZEXT_FEATURE_ENCODING_PARTS == 1
ZEXT_API z_result_t ZEXT_CALL
zext_encoding_get_parts(const z_loaned_encoding_t *encoding,
                        zext_encoding_parts_t *out);
#endif

/* The text of the encoding's id alone, as mime above and NUL-terminated: a
 * static string, never freed. NULL for an id the table does not name;
 * zenoh/bytes for an encoding never set, and for one made from a text whose
 * MIME the table does not name (text_mime reads that one). encoding must not
 * be NULL: it is read unasked. Since revision @abi-revision(encoding-name). */
#if defined(ZEXT_FEATURE_ENCODING_PARTS) && ZEXT_FEATURE_ENCODING_PARTS == 1
ZEXT_API const char *ZEXT_CALL
zext_encoding_name(const z_loaned_encoding_t *encoding);
#endif

/* ================================================ what a write states
 *
 * The functions of a write and of a publisher's declaration, each its upstream
 * twin with one options struct more, the verb's own: a write's own
 * QoS, the links a put is sent on, a bounded retry for links with no room,
 * the one node it goes to or a set of nodes, an attachment (a delete's
 * included) and what became of it. Stable. Each function
 * is in a build with any capability one of its members needs:
 * publication-options for qos, destination, attachment and report;
 * publication-targets for targets and target_count; publication-fallback for
 * fallback and link_report; publication-reached-targets for targets_mode;
 * publish-retry for retry; switch-doors for links. A member whose capability
 * the build lacks, set, is ZEXT_ERR_UNSUPPORTED, and so is a reserved member
 * set. Every options struct
 * is one the library reads, under the SIZED STRUCTS rule; its base is the
 * struct as declared here up to targets, and every member's zero is its
 * absent value, so a NULL or zeroed struct is the upstream twin's call. */

/* What became of a write. */
typedef uint8_t zext_send_outcome_t;
/* Handed to the links it may reach (and the session's own subscribers). */
#define ZEXT_SEND_SENT ((zext_send_outcome_t)0)
/* Its publisher's write filter held it back, nothing matching it; Z_OK. */
#define ZEXT_SEND_HELD_BACK ((zext_send_outcome_t)1)
/* Addressed to a node, or to a set of nodes one of which, no established link
 * reached when the write was made, which the library's log is told too
 * (zext/node.h); or a write made with no link up and no subscriber of the
 * session's own to take it, in a build with publication-fallback (before
 * revision @abi-revision(report-tells-no-route), only where it hands a
 * link_report too); nothing sent, Z_OK. A session that holds no transport
 * refuses such a write instead (send-without-link = refuse; zext/session.h,
 * "before the transport"). */
#define ZEXT_SEND_NO_ROUTE ((zext_send_outcome_t)2)
/* Dropped for congestion: no link that was there had room for it, nor any
 * group. The code is ZEXT_ERR_TRANSPORT_TX_FAILED in a client, in a session the
 * program drives (zext_session_step), and in a peer whose peer-drop-told policy
 * is on. In any other peer it is that code too where no link was there for the
 * write and a group had no room for it, as zenoh-pico's peer in a group answers.
 * Where a link was there for it, it is Z_OK, whether a group had no room beside
 * that link or none was joined, and the session's own subscribers are
 * handed the write: this report, in a build with publication-fallback, and
 * messages_lost_this_life (zext/links.h) on each link tell of the drop there.
 * Before revision @abi-revision(peer-put-past-full-links) every peer's write
 * was answered as under that policy. A write that may not be dropped
 * (Z_CONGESTION_CONTROL_BLOCK) and whose wait for room is spent in a session
 * whose tx-expiry-keeps-session policy is off answers Z_OK in every mode, as
 * its link is closed for it: the code tells no drop, and this report does. */
#define ZEXT_SEND_DROPPED ((zext_send_outcome_t)3)
/* Refused, as the code says; nothing sent. Where the code says the links took
 * none, link_report tells a lack of room (an entry reads ZEXT_SEND_DROPPED)
 * from a link lost, or a session closed, as the write waited (an entry reads
 * ZEXT_SEND_NO_ROUTE) and from no link (no entry). */
#define ZEXT_SEND_REFUSED ((zext_send_outcome_t)4)
/* Some of the links the write was made for took it, and some link did not. Of a
 * write that may not be dropped (Z_CONGESTION_CONTROL_BLOCK), where a link that
 * stands had not taken it as its wait ended, which that link counts in
 * messages_lost_this_life; and of any write that waited for a link, one that
 * may be dropped among them, where that link was lost, or the session closed,
 * before it took the write. The code is then ZEXT_ERR_TRANSPORT_TX_FAILED, from
 * the upstream twin and with no report given too. A session whose
 * send-without-link accepts answers a write that a link lost as sent
 * (ZEXT_SEND_SENT and Z_OK), whether another link took it or none did, and
 * link_report alone names that link; a link with no room is told of under
 * either value. The peers that took the write have it: one who sends the same write again to all sends it to them twice.
 * link_report names the node at the end of each link that did not take it (an
 * entry that reads ZEXT_SEND_DROPPED where the link had no room for it to the
 * end, and ZEXT_SEND_NO_ROUTE where the link was lost, or the session closed,
 * first); a put or delete with those nodes as
 * targets goes to them alone (the session's targeted-publication policy on; it
 * is off by default). Of a write to the nodes of a list that are reached
 * (ZEXT_TARGETS_REACHED), also where it may be dropped or where the session's
 * own subscribers alone took it: the code is the first failure's, or Z_OK where
 * links only had no room for one that may be dropped. link_report names each
 * link's. Since revision @abi-revision(publication-reached-targets). */
#define ZEXT_SEND_PARTIAL ((zext_send_outcome_t)5)

/* How a write to the one node its destination names is sent where no
 * established link reaches that node (the fallback member of a write's
 * options, publication-fallback): to nobody (0), as zenoh-pico's is, or to
 * the one multicast group, of those the session joined, whose members include
 * the node, the first the session joined; its other members take it too. A
 * link up to the node takes the write instead, and no group, whether or not
 * the link has room, so the node takes each write once and in the order they
 * were made. Since revision @abi-revision(publication-fallback); their type
 * zext_write_fallback_t since revision @abi-revision(constant-types). */
typedef uint8_t zext_write_fallback_t;
#define ZEXT_WRITE_FALLBACK_NONE ((zext_write_fallback_t)0)
#define ZEXT_WRITE_FALLBACK_GROUP ((zext_write_fallback_t)1)

/* Who chose the one node a put's destination names (the destination_by member
 * of zext_put_options_t, publication-fallback): the program (0), which the
 * session's targeted-publication policy lets name one, or a library that puts
 * again, to the one node whose link had no room for it, what it put to the key,
 * as a transfer endpoint does (zext/transfer_endpoint.h): no program named that
 * node, and the policy is not asked. Since revision
 * @abi-revision(put-destination-by); their type
 * zext_destination_by_t since revision @abi-revision(constant-types). */
typedef uint8_t zext_destination_by_t;
#define ZEXT_DESTINATION_BY_PROGRAM ((zext_destination_by_t)0)
#define ZEXT_DESTINATION_BY_LIBRARY ((zext_destination_by_t)1)

/* How a write goes to the nodes targets names (the targets_mode member of a
 * write's options, publication-reached-targets): to every one or to none (0),
 * or to each an established link reaches as the write is made, passing over
 * the others (1). Under 1 targets is a list: it may name no node, with a NULL
 * targets or without, and may name a node more than once, which is sent the
 * write once; each link's want of room or failure is that link's alone, and
 * the others take the write. Since revision
 * @abi-revision(publication-reached-targets); their type
 * zext_targets_mode_t since revision @abi-revision(constant-types). */
typedef uint8_t zext_targets_mode_t;
#define ZEXT_TARGETS_ALL_OR_NONE ((zext_targets_mode_t)0)
#define ZEXT_TARGETS_REACHED ((zext_targets_mode_t)1)

/* The bits of zext_qos_t::stated, each naming a member the write states; their
 * type zext_qos_stated_t since revision
 * @abi-revision(constant-types). */
typedef uint32_t zext_qos_stated_t;
#define ZEXT_QOS_CONGESTION_CONTROL ((zext_qos_stated_t)1u << 0)
#define ZEXT_QOS_PRIORITY ((zext_qos_stated_t)1u << 1)
#define ZEXT_QOS_EXPRESS ((zext_qos_stated_t)1u << 2)
#define ZEXT_QOS_RELIABILITY ((zext_qos_stated_t)1u << 3)

/* What became of one write, written before the function returns. A struct the
 * library writes, under the SIZED STRUCTS rule; its base is the whole struct
 * as declared here. reserved is written zero. */
typedef struct zext_send_report_t {
  size_t struct_size;          /* set by the program */
  zext_send_outcome_t outcome;
  uint8_t reserved[7];
} zext_send_report_t;

/* The slot of a report's entry for a link no slot names (a port past the
 * slots zext_link_set_t numbers, zext/links.h). */
#define ZEXT_LINK_SLOT_NONE ((uint8_t)0xFF)

/* Why a send came to its outcome: the reason member of zext_link_outcome_t,
 * below. */
typedef uint8_t zext_send_reason_t;
#define ZEXT_SEND_REASON_NONE ((zext_send_reason_t)0)
#define ZEXT_SEND_REASON_ABORTED ((zext_send_reason_t)1)
#define ZEXT_SEND_REASON_NO_PEER ((zext_send_reason_t)2)

/* What became of one send of a get on one link or group, an entry of a
 * zext_link_report_t. slot: the link's slot, as zext_link_set_t numbers it,
 * or ZEXT_LINK_SLOT_NONE. outcome: _SENT, the link took it; _NO_ROUTE, the
 * link was gone; _DROPPED, the link had no room; _REFUSED, the link or its
 * egress gate refused it. node: the zenoh id of the node at the link's far
 * end, all zero for a group or a peer that named none. reserved is written
 * zero. Since revision @abi-revision(get-link-report).
 *
 * result: the code of a send that came to outcome, as its function answers it
 * for an operation refused for it: Z_OK for _SENT;
 * ZEXT_ERR_TRANSPORT_TX_FAILED for a send no link took, _NO_ROUTE and
 * _DROPPED, though a peer's write whose every link had no room may answer Z_OK
 * (ZEXT_SEND_DROPPED, above); for _REFUSED, ZEXT_ERR_UNSUPPORTED where the link cannot carry
 * the send out as stated and ZEXT_ERR_GENERIC otherwise (a message too large,
 * the egress gate's, a cause not kept). A peer's get is taken though its link
 * ended under it, _NO_ROUTE: it answers Z_OK, and its closure is told by one
 * error reply, "Link lost" (zext/routing.h, A CUT ANSWER). A client's
 * answers its entry's result. A session with no link up asks none and reports
 * no entry, and its get answers Z_OK. Its write answers Z_OK where the session
 * holds its transport all the same, as a peer whose last link ended does, and
 * ZEXT_ERR_TRANSPORT_TX_FAILED where it holds none, as a client does then (Z_OK
 * under send-without-link = accept; zext/session.h, "before the transport"). A
 * closed session reports none either and answers ZEXT_ERR_SESSION_CLOSED:
 * upstream's close leaves its transport standing and still sends, while this
 * library's close ends the session's links.
 * Written zero by a library before revision
 * @abi-revision(link-outcome-result), whose byte it was reserved.
 *
 * reason: why the send came to outcome, where the library judged more than
 * outcome says: ZEXT_SEND_REASON_ABORTED, the link was up when the operation
 * was decided for it and ended within the call that sent it, or before, so
 * whether the send reached the peer is not known (outcome _NO_ROUTE);
 * ZEXT_SEND_REASON_NO_PEER, the group held no member when its
 * send was decided; ZEXT_SEND_REASON_NONE otherwise. Written zero by a
 * library before revision @abi-revision(link-outcome-reason), whose byte it
 * was reserved.
 *
 * 24 bytes, and stays so, as an element of the program's array: a later member
 * takes reserved bytes. */
typedef struct zext_link_outcome_t {
  uint8_t slot;
  zext_send_outcome_t outcome;
  z_result_t result;
  zext_send_reason_t reason;
  uint8_t reserved[4];
  z_id_t node;
} zext_link_outcome_t;

/* How a link report notes the send of a group (the group_entries member of
 * zext_link_report_t): once, by the group's slot and an all-zero node (0);
 * or once for each member the group's table holds as the send is decided,
 * each entry with the group's slot, the member's zenoh id and the group's
 * outcome and result, a group that holds no member noted once as under 0
 * (1). Since revision @abi-revision(link-report-group-members); their type
 * zext_group_entries_t since revision @abi-revision(constant-types). */
typedef uint8_t zext_group_entries_t;
#define ZEXT_GROUP_ENTRIES_ONCE ((zext_group_entries_t)0)
#define ZEXT_GROUP_ENTRIES_PER_MEMBER ((zext_group_entries_t)1)

/* What became of each send of one get, link by link, in an array the program
 * owns (link-report): one entry for each link or group a send of it was
 * decided for, in the order the session decided them, a group once unless
 * group_entries says otherwise. entries
 * and capacity are the program's, entries NULL only with a capacity of zero.
 * count and past_capacity are written before the function returns, on every
 * path it read the report on: count, the entries written from the first;
 * past_capacity, the sends that found no room left. Nothing is allocated. A
 * struct the library reads and writes, under the SIZED STRUCTS rule; its base
 * ends where group_entries begins, so a program built before it notes each
 * group once. Z_EINVAL for a NULL entries with a capacity, and, since revision
 * @abi-revision(unnamed-values-answers), for a group_entries that is no
 * ZEXT_GROUP_ENTRIES_* value; ZEXT_ERR_UNSUPPORTED for a reserved_size, or a
 * reserved_group_entries byte, not zero. Since revision
 * @abi-revision(get-link-report). */
typedef struct zext_link_report_t {
  size_t struct_size; /* set by the program */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  zext_link_outcome_t *entries;
  size_t capacity;
  size_t count;
  size_t past_capacity;
  zext_group_entries_t group_entries; /* a ZEXT_GROUP_ENTRIES_* value */
  uint8_t reserved_group_entries[7]; /* zero */
} zext_link_report_t;

/* The QoS one write states, laid over the write's for that write alone (a
 * publisher keeps its own): a bundle of every write's options, with no
 * struct_size of its own. Each member holds the value of zenoh-pico's enum in
 * one byte and is read only where stated names it; a stated value the enum
 * does not name is Z_EINVAL, a stated bit this library does not name
 * ZEXT_ERR_UNSUPPORTED. All zero states nothing. 8 bytes, and stays so: it
 * lies inside every write's options, so a later member is one of theirs. */
typedef struct zext_qos_t {
  zext_qos_stated_t stated;   /* ZEXT_QOS_* of the members it states */
  uint8_t congestion_control; /* a z_congestion_control_t value */
  uint8_t priority;           /* a z_priority_t value, 1 to 7 */
  uint8_t reliability;        /* a z_reliability_t value */
  bool is_express;
} zext_qos_t;

/* A bounded retry of a write no link has room for (policy
 * publisher-admission-retry): a bundle of every write's options, with no
 * struct_size of its own. The frame is offered to the links without waiting
 * for room, and when some link had none the write waits delay_us and offers
 * it again to the links that had none and to no other, up to attempts
 * further passes: each link on its own, so a link that took it is not offered
 * it again and does not end the retry of one that had no room. It is carried
 * out whatever the write's congestion control, Z_CONGESTION_CONTROL_DROP
 * among them. A link that found no room on the last pass is not sent the
 * frame: the write answers Z_OK where another link, a group or a subscriber
 * of the session took it, and ZEXT_ERR_BUSY where none did, the session and
 * its links as they were. Every value of each member is taken: attempts of
 * zero states no retry, and the passes of a delay_us of zero follow one
 * another with the processor given up once between them. Any other delay_us is
 * the least a wait lasts: it ends as late as the host's timer does, on Linux
 * by the calling thread's timer slack, 50 us unless the program set another
 * (PR_SET_TIMERSLACK).
 *
 * A put that would leave as a chain of fragments longer than a link's queue
 * is one no send that does not wait begins, so a retry could reach that link
 * only by waiting for room: the link is refused the put, nothing is sent on
 * it, and the function answers ZEXT_ERR_UNSUPPORTED; a link offered the put
 * earlier in the same pass keeps what it took. 8 bytes, and stays so: it lies
 * inside every write's options, so a later member is one of theirs. */
typedef struct zext_retry_t {
  uint32_t attempts; /* further passes after the first; 0 for no retry */
  uint32_t delay_us; /* the wait before each further pass, in microseconds */
} zext_retry_t;

/* What a put states beside its upstream options. */
typedef struct zext_put_options_t {
  size_t struct_size; /* set by the program */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  zext_qos_t qos;
  zext_link_set_t links;       /* no slot for every link */
  zext_retry_t retry;          /* all zero for none */
  const z_id_t *destination;   /* borrowed; NULL for every node */
  z_moved_bytes_t *attachment; /* NULL for none */
  zext_send_report_t *report;  /* NULL for none */
#if UINTPTR_MAX == 0xFFFFFFFFu
  uint32_t reserved_tail; /* zero; the base ends on 8 bytes everywhere */
#endif
  /* Past the base, since revision @abi-revision(publication-targets): */
  const z_id_t *targets; /* borrowed; target_count ids; NULL for none */
  size_t target_count;   /* zero with a NULL targets */
  /* Past the set, since revision @abi-revision(publication-fallback): */
  zext_write_fallback_t fallback; /* ZEXT_WRITE_FALLBACK_*, with a
                                   * destination */
  zext_destination_by_t destination_by; /* ZEXT_DESTINATION_BY_*; zero from
                                         * a program */
  uint8_t reserved_fallback[6];    /* zero */
  zext_link_report_t *link_report; /* NULL for none */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_link_report; /* zero; link_report takes 8 bytes everywhere */
#endif
  /* Past the report, since revision
   * @abi-revision(publication-reached-targets): */
  zext_targets_mode_t targets_mode; /* ZEXT_TARGETS_* */
  uint8_t reserved_targets_mode[7]; /* zero */
} zext_put_options_t;

/* What a delete states beside its upstream options. */
typedef struct zext_delete_options_t {
  size_t struct_size; /* set by the program */
  zext_qos_t qos;
  zext_retry_t retry;          /* all zero for none */
  const z_id_t *destination;   /* borrowed; NULL for every node */
  z_moved_bytes_t *attachment; /* NULL for none */
  zext_send_report_t *report;  /* NULL for none */
  /* Past the base, since revision @abi-revision(publication-targets): */
  const z_id_t *targets; /* borrowed; target_count ids; NULL for none */
  size_t target_count;   /* zero with a NULL targets */
  /* Past the set, since revision @abi-revision(publication-fallback): */
  zext_write_fallback_t fallback; /* ZEXT_WRITE_FALLBACK_*, with a
                                   * destination */
  uint8_t reserved_fallback[7];    /* zero */
  zext_link_report_t *link_report; /* NULL for none */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_link_report; /* zero; link_report takes 8 bytes everywhere */
#endif
  /* Past the report, since revision
   * @abi-revision(publication-reached-targets): */
  zext_targets_mode_t targets_mode; /* ZEXT_TARGETS_* */
  uint8_t reserved_targets_mode[7]; /* zero */
  /* Past the mode, since revision @abi-revision(delete-on-a-link-set): */
  zext_link_set_t links; /* no slot for every link */
} zext_delete_options_t;

/* What a publisher's put states beside its upstream options. */
typedef struct zext_publisher_put_options_t {
  size_t struct_size; /* set by the program */
  zext_qos_t qos;
  zext_retry_t retry;          /* all zero for none */
  const z_id_t *destination;   /* NULL; see zext_publisher_put */
  z_moved_bytes_t *attachment; /* NULL for none */
  zext_send_report_t *report;  /* NULL for none */
  /* Past the base, since revision @abi-revision(publication-targets): */
  const z_id_t *targets; /* borrowed; target_count ids; NULL for none */
  size_t target_count;   /* zero with a NULL targets */
  /* Past the set, since revision @abi-revision(publication-fallback): */
  zext_write_fallback_t fallback; /* ZEXT_WRITE_FALLBACK_*, with a
                                   * destination */
  uint8_t reserved_fallback[7];    /* zero */
  zext_link_report_t *link_report; /* NULL for none */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_link_report; /* zero; link_report takes 8 bytes everywhere */
#endif
  /* Past the report, since revision
   * @abi-revision(publication-reached-targets): */
  zext_targets_mode_t targets_mode; /* ZEXT_TARGETS_* */
  uint8_t reserved_targets_mode[7]; /* zero */
} zext_publisher_put_options_t;

/* What a publisher's delete states beside its upstream options. */
typedef struct zext_publisher_delete_options_t {
  size_t struct_size; /* set by the program */
  zext_qos_t qos;
  zext_retry_t retry;          /* all zero for none */
  const z_id_t *destination;   /* NULL; see zext_publisher_put */
  z_moved_bytes_t *attachment; /* NULL for none */
  zext_send_report_t *report;  /* NULL for none */
  /* Past the base, since revision @abi-revision(publication-targets): */
  const z_id_t *targets; /* borrowed; target_count ids; NULL for none */
  size_t target_count;   /* zero with a NULL targets */
  /* Past the set, since revision @abi-revision(publication-fallback): */
  zext_write_fallback_t fallback; /* ZEXT_WRITE_FALLBACK_*, with a
                                   * destination */
  uint8_t reserved_fallback[7];    /* zero */
  zext_link_report_t *link_report; /* NULL for none */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_link_report; /* zero; link_report takes 8 bytes everywhere */
#endif
  /* Past the report, since revision
   * @abi-revision(publication-reached-targets): */
  zext_targets_mode_t targets_mode; /* ZEXT_TARGETS_* */
  uint8_t reserved_targets_mode[7]; /* zero */
} zext_publisher_delete_options_t;

/* What a publisher's declaration states beside its upstream options: its
 * properties for its life, which no change of its settings moves. Its base
 * ends at schema_capacity, which is there since revision
 * @abi-revision(publisher-metadata); matching_listeners is there since
 * revision @abi-revision(publisher-listeners). */
typedef struct zext_publisher_options_t {
  size_t struct_size; /* set by the program */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  zext_link_set_t links;     /* no slot for every link */
  const z_id_t *destination; /* borrowed; NULL for every node */
#if UINTPTR_MAX == 0xFFFFFFFFu
  uint32_t reserved_tail; /* zero; the base ends on 8 bytes everywhere */
#endif
  uint32_t schema_capacity;     /* the bytes reserved for the schema of an */
  uint32_t attachment_capacity; /* encoding, and for an attachment, that
                                   zext_publisher_set_metadata gives it */
  uint32_t matching_listeners;  /* of the session's, reserved for its own */
  uint32_t reserved_end;        /* zero */
  /* Past the base, since revision @abi-revision(entity-link-rules): */
  zext_link_rule_t link_rule; /* ZEXT_LINK_RULE_* bits; zero: as before */
  uint8_t reserved_rule[6]; /* zero */
} zext_publisher_options_t;

/* The writes. Each function is its upstream twin when ext is NULL or states
 * nothing. Otherwise: the stated QoS is laid over the write's for this write
 * alone; links limits a put or a delete to those links, admitted by the
 * session's entity-link-restriction policy (ZEXT_ERR_POLICY_OFF while it is
 * off; ZEXT_ERR_UNSUPPORTED from a library without switch-doors, and a
 * delete's also from one without publication-reached-targets); the retry is
 * admitted by the session's publisher-admission-retry policy
 * (ZEXT_ERR_POLICY_OFF while it is off; a publisher keeps its session's from
 * its declaration), a library that cannot carry one out answers
 * ZEXT_ERR_UNSUPPORTED, and a write no link had room for on any pass is
 * ZEXT_ERR_BUSY; the attachment is the write's (on a put, Z_EINVAL
 * when its options carry one too, both spent, nothing sent); a destination
 * sends the write to that node alone, on the one link that reaches it, to no
 * multicast group and to no subscriber of the session, admitted by the
 * session's targeted-publication policy (ZEXT_ERR_POLICY_OFF while it is off;
 * Z_EINVAL for an all-zero id; ZEXT_ERR_UNSUPPORTED on a publisher's write,
 * whose reach is fixed when it is declared: zext_declare_publisher below, or
 * zext_put for a write of its own). targets sends the write to every node of
 * the set or to none: once to each, on the link that reaches it, to no
 * multicast group, and to the session's own subscribers, once, where the set
 * names the session's own node (and its locality admits them); judged once for
 * the whole write, before anything is sent, so a set one node of which no
 * established link reaches (or the write's locality or links exclude) is sent
 * to none, ZEXT_SEND_NO_ROUTE and Z_OK. Admitted by the session's
 * targeted-publication policy, a publisher's write by its session's as the
 * publisher was declared (ZEXT_ERR_POLICY_OFF while it is off); Z_EINVAL for
 * a set beside a destination, on a publisher declared for one node, of no id,
 * with an all-zero id or an id it repeats; ZEXT_ERR_NULL for a target_count
 * with a NULL targets. fallback (publication-fallback, with a destination):
 * ZEXT_WRITE_FALLBACK_GROUP sends a write to a node no established link
 * reaches to the one group that holds it, as above; with no group holding it
 * the write is sent nothing, ZEXT_SEND_NO_ROUTE and Z_OK; a fallback with no
 * destination is ZEXT_ERR_UNSUPPORTED, and so is one on a publisher's write,
 * which states no destination. destination_by (a put's):
 * ZEXT_DESTINATION_BY_LIBRARY with no destination is ZEXT_ERR_UNSUPPORTED. A
 * fallback, a destination_by or a targets_mode of a value not named above is
 * Z_EINVAL, since revision @abi-revision(unnamed-values-answers). link_report
 * (publication-fallback): what became of each send of the write, link by
 * link, in the get's report (zext_link_report_t): one entry for the link that
 * took a write to one node, or for the group it fell back to, by its slot and
 * no node. A report the call cannot fill refuses the write with the code its
 * reading answers, nothing sent, and its counts are written on every path
 * that read it; a library that cannot say what became of each send apart, or
 * a write sent all or none, with a retry or to a set, answers
 * ZEXT_ERR_UNSUPPORTED, nothing sent. targets_mode
 * (publication-reached-targets): ZEXT_TARGETS_REACHED sends the write to each
 * node of targets an established link reaches, once, and to the session's own
 * subscribers where targets names the session's own node, as a set does, and
 * to no multicast group; a node none reaches is passed over, and where none of
 * them is reached, or targets names none, the write is sent nothing, a retry
 * not begun, ZEXT_SEND_NO_ROUTE and Z_OK. Its refusals are a set's but the two
 * a list allows, no id and an id it repeats. It may state a retry and a link_report together, and
 * a library that cannot say what became of each send apart refuses it with
 * ZEXT_ERR_UNSUPPORTED, nothing sent. The write to a set begins once the link
 * of every node of it has room for the write, or for as much of it as the
 * link's queue holds, and is sent to none while one has not: a dropping write
 * is ZEXT_SEND_DROPPED then, and a blocking one is refused as the upstream call
 * is once its wait for room ends. Once begun it goes on to its end on every
 * link, however long that takes. Where a link it waits for is lost on the way,
 * the others have the write whole and the node at that link's end may have
 * received none of it: ZEXT_SEND_PARTIAL (ZEXT_SEND_SENT where send-without-link
 * accepts). One lost with a short write still in its stack is not told. Where a
 * link of the set, or the session, is lost as the write waits to begin, or every
 * link that began it is lost, no node has the write whole: ZEXT_SEND_REFUSED and
 * ZEXT_ERR_TRANSPORT_TX_FAILED, or ZEXT_SEND_NO_ROUTE and Z_OK in a session whose
 * send-without-link accepts.
 * The payload, the attachment and the options' moved values are
 * consumed on every path that read the struct, as the upstream call consumes
 * them; each refusal sends nothing. In this order:
 * the struct's size rule, a reserved member, a member of a capability the
 * build lacks and a short report; a member out of its range; ZEXT_ERR_NULL
 * for a NULL session or publisher; then each policy. The report is written
 * last, on every path that read the struct; a short report is Z_EINVAL.
 * Requires: any of publication-options, publish-retry, switch-doors. */
#if (defined(ZEXT_FEATURE_PUBLICATION_OPTIONS) && \
     ZEXT_FEATURE_PUBLICATION_OPTIONS == 1) || \
    (defined(ZEXT_FEATURE_PUBLISH_RETRY) && ZEXT_FEATURE_PUBLISH_RETRY == 1) || \
    (defined(ZEXT_FEATURE_SWITCH_DOORS) && ZEXT_FEATURE_SWITCH_DOORS == 1)
/* Nothing stated, written no further than struct_size, which is kept. */
ZEXT_API void ZEXT_CALL zext_put_options_default(zext_put_options_t *options);
ZEXT_API z_result_t ZEXT_CALL
zext_put(const z_loaned_session_t *session, const z_loaned_keyexpr_t *keyexpr,
         z_moved_bytes_t *payload, const z_put_options_t *options,
         const zext_put_options_t *ext);
#endif
/* Requires: any of publication-options, publish-retry. */
#if (defined(ZEXT_FEATURE_PUBLICATION_OPTIONS) && \
     ZEXT_FEATURE_PUBLICATION_OPTIONS == 1) || \
    (defined(ZEXT_FEATURE_PUBLISH_RETRY) && ZEXT_FEATURE_PUBLISH_RETRY == 1)
ZEXT_API void ZEXT_CALL
zext_delete_options_default(zext_delete_options_t *options);
ZEXT_API void ZEXT_CALL
zext_publisher_put_options_default(zext_publisher_put_options_t *options);
ZEXT_API void ZEXT_CALL
zext_publisher_delete_options_default(zext_publisher_delete_options_t *options);
ZEXT_API z_result_t ZEXT_CALL zext_delete(const z_loaned_session_t *session,
                                          const z_loaned_keyexpr_t *keyexpr,
                                          const z_delete_options_t *options,
                                          const zext_delete_options_t *ext);
ZEXT_API z_result_t ZEXT_CALL
zext_publisher_put(const z_loaned_publisher_t *publisher,
                   z_moved_bytes_t *payload,
                   const z_publisher_put_options_t *options,
                   const zext_publisher_put_options_t *ext);
ZEXT_API z_result_t ZEXT_CALL
zext_publisher_delete(const z_loaned_publisher_t *publisher,
                      const z_publisher_delete_options_t *options,
                      const zext_publisher_delete_options_t *ext);
#endif

/* z_declare_publisher when ext is NULL or states nothing. links limits every
 * put and delete of the publisher to those links, which its write filter
 * keeps, admitted by the session's entity-link-restriction policy
 * (ZEXT_ERR_POLICY_OFF while it is off). A destination makes every put and
 * delete of the publisher go to that node alone, on the one link that reaches
 * it, to no multicast group and to no subscriber of the session; its write
 * filter and its matching listeners count that node's subscribers alone, and
 * its allowed_destination reads back as Z_LOCALITY_REMOTE (Z_EINVAL for
 * options declaring it Z_LOCALITY_SESSION_LOCAL). Admitted by the session's
 * targeted-publication policy: ZEXT_ERR_POLICY_OFF while it is off; Z_EINVAL
 * for an all-zero id; ZEXT_ERR_UNSUPPORTED from a library that addresses no
 * publisher. The capacities are reserved in the session as the publisher is
 * declared, with the publisher-metadata capability (ZEXT_ERR_UNSUPPORTED for
 * one that is not zero without it): ZEXT_ERR_SYSTEM_OUT_OF_MEMORY where the
 * session has no room for them. So are matching_listeners of the session's
 * MAX_MATCHING_LISTENERS: that many may be declared on the publisher while it
 * stands, whatever is declared on another, which is refused where only
 * reserved ones are left; ZEXT_ERR_SYSTEM_OUT_OF_MEMORY where too few are.
 * The options' moved encoding is consumed on every path once publisher is a
 * valid out-parameter, and a refused declaration leaves publisher null.
 * Requires: any of publication-options, publisher-metadata, switch-doors. */
#if (defined(ZEXT_FEATURE_PUBLICATION_OPTIONS) && \
     ZEXT_FEATURE_PUBLICATION_OPTIONS == 1) || \
    (defined(ZEXT_FEATURE_PUBLISHER_METADATA) && \
     ZEXT_FEATURE_PUBLISHER_METADATA == 1) || \
    (defined(ZEXT_FEATURE_SWITCH_DOORS) && ZEXT_FEATURE_SWITCH_DOORS == 1)
/* Nothing stated, written no further than struct_size, which is kept. */
ZEXT_API void ZEXT_CALL
zext_publisher_options_default(zext_publisher_options_t *options);
ZEXT_API z_result_t ZEXT_CALL zext_declare_publisher(
    const z_loaned_session_t *session, z_owned_publisher_t *publisher,
    const z_loaned_keyexpr_t *keyexpr, const z_publisher_options_t *options,
    const zext_publisher_options_t *ext);
#endif

/* ================================================ a live publisher's settings
 *
 * The QoS a publisher sends with, read back and changed for its next writes,
 * and the encoding its puts go with, read as its parts, in a build with the
 * publisher-settings capability; the metadata its writes carry, held by the
 * publisher, in a build with the publisher-metadata capability, which brings
 * publisher-settings. Stable; each off by default. */

/* The bits of zext_publisher_settings_t::stated naming allowed_destination,
 * is_timestamped, retry and is_matching; the others are the ZEXT_QOS_* bits
 * above. */
#define ZEXT_QOS_DESTINATION ((zext_qos_stated_t)1u << 4)
#define ZEXT_QOS_TIMESTAMP ((zext_qos_stated_t)1u << 5)
#define ZEXT_QOS_RETRY ((zext_qos_stated_t)1u << 6)
#define ZEXT_QOS_MATCHING ((zext_qos_stated_t)1u << 7)

/* A publisher's settings. A struct the library writes and reads, under the
 * SIZED STRUCTS rule; its base ends at is_timestamped, which is there since
 * revision @abi-revision(publisher-timestamp), and retry since revision
 * @abi-revision(publisher-retry): a program built before one hands a shorter
 * struct, whose stated names it neither way. is_matching is there since
 * revision @abi-revision(publisher-takes-matching), where a reserved byte
 * was. The members hold the values of zenoh-pico's enums in one byte each; the
 * reserved members are zero. */
typedef struct zext_publisher_settings_t {
  size_t struct_size;            /* set by the program */
  zext_qos_stated_t stated;      /* ZEXT_QOS_* of the members it holds */
  uint8_t congestion_control;    /* a z_congestion_control_t value */
  uint8_t priority;              /* a z_priority_t value, 1 to 7 */
  uint8_t reliability;           /* a z_reliability_t value */
  bool is_express;
  uint8_t allowed_destination;   /* a z_locality_t value */
  uint8_t reserved[7];
  bool is_timestamped;           /* whether each write carries a timestamp */
  bool is_matching;              /* whether it takes a matching listener */
  uint8_t reserved_end[6];
  zext_retry_t retry;            /* each write's retry; no attempts: none */
} zext_publisher_settings_t;

/* The bits of zext_publisher_metadata_t::stated and
 * zext_publisher_capacity_t::metadata; their type since revision
 * @abi-revision(constant-types). */
typedef uint32_t zext_metadata_stated_t;
#define ZEXT_METADATA_ENCODING ((zext_metadata_stated_t)1u << 0)
#define ZEXT_METADATA_ATTACHMENT ((zext_metadata_stated_t)1u << 1)
#define ZEXT_METADATA_SOURCE_INFO ((zext_metadata_stated_t)1u << 2)

/* A publisher's metadata, what its writes that state none of their own carry.
 * A struct the library writes and reads, under the SIZED STRUCTS rule, since
 * revision @abi-revision(publisher-metadata). Each member is BORROWED: from
 * the program for a change, which copies it; from the publisher for a read,
 * until the publisher's metadata is changed again or it is undeclared. */
typedef struct zext_publisher_metadata_t {
  size_t struct_size; /* set by the program */
  zext_metadata_stated_t stated; /* ZEXT_METADATA_* of the members it holds */
  uint32_t reserved;  /* zero */
  const z_loaned_encoding_t *encoding; /* NULL for none */
  const uint8_t *attachment;           /* NULL for none */
  size_t attachment_len;               /* its bytes; 0 for NULL */
  const z_source_info_t *source_info;  /* NULL for none */
} zext_publisher_metadata_t;

/* What is reserved for a publisher, fixed when it is declared
 * (zext_publisher_options_t): what its metadata may be, and its matching
 * listeners. A struct the library writes, under the SIZED STRUCTS rule, since
 * revision @abi-revision(publisher-metadata); its base ends at
 * matching_listeners, which is there since revision
 * @abi-revision(publisher-listeners). */
typedef struct zext_publisher_capacity_t {
  size_t struct_size;           /* set by the program */
  zext_metadata_stated_t metadata; /* ZEXT_METADATA_* a change may state: each
                                   but the attachment of a publisher with no
                                   room for one */
  uint32_t schema_capacity;     /* the most bytes of an encoding's schema */
  uint32_t attachment_capacity; /* the most bytes of an attachment */
  uint32_t reserved;            /* zero */
  uint32_t matching_listeners;  /* the matching listeners reserved for it */
  uint32_t reserved_end;        /* zero */
} zext_publisher_capacity_t;

#if defined(ZEXT_FEATURE_PUBLISHER_SETTINGS) && ZEXT_FEATURE_PUBLISHER_SETTINGS == 1
/* Writes every member the struct holds, stated naming them all. Z_OK;
 * ZEXT_ERR_NULL for a NULL publisher or out; Z_EINVAL for a struct_size short
 * of the base. */
ZEXT_API z_result_t ZEXT_CALL
zext_publisher_get_settings(const z_loaned_publisher_t *publisher,
                            zext_publisher_settings_t *out);
/* Changes the members stated names, from the publisher's next write on; a
 * write in flight on another thread is sent wholly with the settings before
 * or wholly with those after, and judged by its write filter by the
 * destination it was sent with. A changed allowed_destination moves what the
 * publisher's write filter counts: its matching status and its matching
 * listeners, told of a change, count by the new one. With is_timestamped, each
 * put and delete whose options carry no timestamp carries the session's next
 * time, as z_timestamp_new gives it, and one the session has no time for is
 * refused with that function's code; a publisher is declared without it. A
 * session whose entity-timestamp-opt-in policy is on takes a write whose
 * options carry a timestamp from no publisher without it, which answers
 * ZEXT_ERR_UNSUPPORTED and sends nothing. With
 * is_matching false, z_publisher_declare_matching_listener and
 * z_publisher_declare_background_matching_listener refuse the publisher with
 * ZEXT_ERR_POLICY_OFF, the moved closure let go of and no listener declared;
 * the listeners it has stay, and are told. A publisher is declared with it
 * true. With retry, in a build with the publish-retry capability, each put
 * and delete that states none of its own is offered again to the links that
 * had no room, as the retry of zext_publisher_put is, and is ZEXT_ERR_BUSY
 * where no link had room on any pass; attempts of zero takes it away. The
 * settings read back are taken whole. Refused, nothing changes: ZEXT_ERR_NULL for a
 * NULL argument; Z_EINVAL for a short struct, a stated member the struct ends
 * before, a value the enum does not name, or a destination admitting the session's own subscribers on a publisher declared
 * for one node; ZEXT_ERR_UNSUPPORTED for a stated bit, a reserved byte or a
 * byte past the struct this library does not have, for
 * Z_LOCALITY_SESSION_LOCAL in a build that delivers to none of the session's
 * own (Z_LOCALITY_ANY is taken there and sends to the peers alone, read back
 * as Z_LOCALITY_REMOTE), and for a retry the library carries out none of;
 * ZEXT_ERR_POLICY_OFF for a retry while the
 * session's publisher-admission-retry policy is off;
 * ZEXT_ERR_SYSTEM_OUT_OF_MEMORY where the session has no room to keep one;
 * ZEXT_ERR_GENERIC for a publisher of a closed session. */
ZEXT_API z_result_t ZEXT_CALL
zext_publisher_set_settings(const z_loaned_publisher_t *publisher,
                            const zext_publisher_settings_t *settings);
/* Writes the encoding the publisher's puts that state none go with, the one
 * its metadata was changed to or else the one it was declared with, as
 * zext_encoding_get_parts writes one, its schema valid until the publisher's
 * metadata is changed or it is undeclared. ZEXT_ERR_NOT_FOUND for a publisher
 * with none, nothing written. */
ZEXT_API z_result_t ZEXT_CALL
zext_publisher_get_encoding(const z_loaned_publisher_t *publisher,
                            zext_encoding_parts_t *out);
#endif

#if defined(ZEXT_FEATURE_PUBLISHER_METADATA) && \
    ZEXT_FEATURE_PUBLISHER_METADATA == 1
/* Changes the members stated names of what the publisher's writes carry, from
 * its next write on, each copied: the attachment and the source by each put
 * and delete that states none of its own, the encoding by each put that
 * states none. A member stated and NULL is carried no more, a source of an
 * all-zero id is none, and an encoding no more carried leaves the one the
 * publisher was declared with; a write in flight on another thread carries
 * wholly what stood before or wholly what stands after. The metadata read
 * back is taken whole. Refused, nothing changes: ZEXT_ERR_NULL for a NULL
 * argument; Z_EINVAL for a short struct or a length with no attachment;
 * ZEXT_ERR_UNSUPPORTED for a stated bit or a reserved byte this library does
 * not have; ZEXT_ERR_SYSTEM_OUT_OF_MEMORY for a schema or an attachment past
 * the publisher's capacity (never cut to it), and where the session has no
 * room left to keep the rest; ZEXT_ERR_BUSY while another thread changes the
 * publisher's metadata, and while a write is still sent with what the change
 * before this one replaced. */
ZEXT_API z_result_t ZEXT_CALL
zext_publisher_set_metadata(const z_loaned_publisher_t *publisher,
                            const zext_publisher_metadata_t *metadata);
/* Writes the metadata zext_publisher_set_metadata gave the publisher, stated
 * naming the members it holds. Z_OK; ZEXT_ERR_NULL for a NULL argument;
 * Z_EINVAL for a short struct. */
ZEXT_API z_result_t ZEXT_CALL
zext_publisher_get_metadata(const z_loaned_publisher_t *publisher,
                            zext_publisher_metadata_t *out);
/* Writes what is reserved for the publisher. Z_OK; ZEXT_ERR_NULL for a NULL
 * argument; Z_EINVAL for a short struct. */
ZEXT_API z_result_t ZEXT_CALL
zext_publisher_get_capacity(const z_loaned_publisher_t *publisher,
                            zext_publisher_capacity_t *out);
#endif

/* ================================================ waiting for what was sent
 *
 * Waits until everything the session was handed before this call, by any of its
 * threads and entities (puts, deletes, replies, queries, declarations), got as
 * far as options->level says, at every receiver it was meant for: the far end
 * of each link, and each group. So it waits behind another thread's large value
 * too; it is no wait for one put. What is sent after the call began is not asked
 * for; where a link keeps it among the rest, the call may wait for some of it
 * too. A program that never calls it is served as before: no send waits for
 * more, and none is answered otherwise.
 *
 *   zext_send_wait_options_t o = {.struct_size = sizeof o, .timeout_ms = 500};
 *   zext_send_wait_report_t r = {.struct_size = sizeof r};
 *   if (zext_session_send_wait(z_loan(session), &o, &r) == Z_OK) {
 *       // all of it is written, and nothing was lost
 *   }
 *   o.messages_lost_seen = r.messages_lost;  // told once, not again
 *
 * ZEXT_SEND_WAIT_WRITTEN: the last byte was taken by the link's socket (or by
 * the program's own transport). It says nothing of the peer.
 * ZEXT_SEND_WAIT_TAKEN: the program at the receiver took it, its callback back
 * or the memory lent to it given up. A router there took it itself: what lies
 * past the router is not told. That the program did its work is not told
 * either: a query and its answer tell that. In a group the receivers are the
 * members the session knew as the call began, all of them; one that leaves, or
 * whose lease ends, is waited for no more. One that listens and never said it
 * is there is no member, and nothing is told of it.
 *
 * TAKEN needs a receiver that tells how far its program read, which one of
 * another library or of an older revision does not. Where any does not, one
 * member of a group being enough, the call waits for nothing and answers
 * ZEXT_ERR_SEND_NOT_TOLD, receivers_not_told saying how many; or, with
 * where_not_told = ZEXT_SEND_WAIT_NOT_TOLD_WRITTEN, each of those is waited for
 * as WRITTEN and the others as TAKEN, and receivers_not_told still counts them.
 * It never answers Z_OK for a level it does not know was reached.
 *
 * Z_OK             all of it got there and nothing was lost.
 * ZEXT_ERR_SEND_LOST
 *                  some of it, or of what was sent before, was lost since the
 *                  program last looked: messages_lost is above
 *                  options->messages_lost_seen, or, for TAKEN,
 *                  messages_not_taken above options->messages_not_taken_seen.
 *                  The wait went on to its end all the same: receivers_waiting
 *                  is 0 where nothing waits any more, and above it where
 *                  timeout_ms went by first.
 * ZEXT_ERR_SEND_NOT_YET
 *                  timeout_ms went by first, and nothing was lost:
 *                  receivers_waiting receivers still wait for some of it. It
 *                  stays where it is and may still leave: a program that sends
 *                  it again sends it twice.
 * ZEXT_ERR_SEND_NOT_TOLD as above, nothing waited for.
 * ZEXT_ERR_NULL for a NULL session or a NULL options: there is no wait of a
 * default length. Z_EINVAL for a struct_size short of its struct, or a level or
 * a where_not_told no name below is the value of. ZEXT_ERR_UNSUPPORTED for a
 * reserved byte set, or an options longer than this library's with a byte set
 * past it. ZEXT_ERR_SESSION_CLOSED for a session closed before the call. A
 * session closed during it, by another thread, ends the wait as each of its
 * links ends: Z_OK or ZEXT_ERR_SEND_LOST, as they wrote what they held or not.
 *
 * What is NOT lost: a write its publisher's filter held back, nothing matching
 * it (ZEXT_SEND_HELD_BACK), and one with no route (ZEXT_SEND_NO_ROUTE): neither
 * was handed to a link. A write that may be dropped and was, for want of room,
 * is lost, and counted, whatever its call answered.
 *
 * THE WAIT ENDS, for each receiver, once it got there, once the link or the
 * member ended (what the link had not written is lost), or once timeout_ms went
 * by. A message dropped as its own time was up ends its part of the wait too. A
 * receiver that lives and reads nothing ends none of these but the last.
 *
 * INSIDE A CALLBACK of the library's, of any session, it never waits, whatever
 * timeout_ms says: the thread that would hear the receiver is the one it runs
 * on. It looks once and answers as with a timeout_ms of 0.
 * @arm(multi-threaded)
 * A session the program steps (no read task) is stepped by the wait: callbacks
 * run inside it, on the thread that called. Under ZEXT_DRIVE_APPLICATION a
 * call from another thread than the drive thread answers
 * ZEXT_ERR_NOT_DRIVE_THREAD, unless its timeout_ms is 0.
 * @arm-end
 * @arm(single-threaded)
 * The wait steps the session, as zext_session_step does: callbacks run inside
 * it.
 * @arm-end
 * A batch the program holds open (zp_batch_start) is sent by the call, as
 * zp_batch_flush sends it, and stays open.
 *
 * Since revision @abi-revision(send-wait). Requires: send-wait. Stable. */

/* How far (options->level). */
typedef uint8_t zext_send_wait_level_t;
#define ZEXT_SEND_WAIT_WRITTEN ((zext_send_wait_level_t)0)
#define ZEXT_SEND_WAIT_TAKEN ((zext_send_wait_level_t)1)

/* What to do about a receiver that does not tell it (where_not_told). */
typedef uint8_t zext_send_wait_not_told_t;
#define ZEXT_SEND_WAIT_NOT_TOLD_REFUSE ((zext_send_wait_not_told_t)0)
#define ZEXT_SEND_WAIT_NOT_TOLD_WRITTEN ((zext_send_wait_not_told_t)1)

/* Read by the library, under the SIZED STRUCTS rule: every member's zero is its
 * default. */
typedef struct zext_send_wait_options_t {
  size_t struct_size; /* sizeof this struct, set by the program */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  zext_send_wait_level_t level; /* how far; 0: ZEXT_SEND_WAIT_WRITTEN */
  zext_send_wait_not_told_t where_not_told; /* 0: ..._NOT_TOLD_REFUSE */
  uint8_t reserved[2];    /* zero */
  uint32_t timeout_ms;    /* on the session's clock; 0: look once */
  uint64_t messages_lost_seen;      /* the two counts of the program's last */
  uint64_t messages_not_taken_seen; /* report: what they hold is not told again */
} zext_send_wait_options_t;

/* Written by the library with every answer but ZEXT_ERR_NULL, Z_EINVAL,
 * ZEXT_ERR_UNSUPPORTED, ZEXT_ERR_NOT_DRIVE_THREAD and ZEXT_ERR_SESSION_CLOSED,
 * under the SIZED STRUCTS rule. NULL where the program wants none. No message is
 * in both counts. */
typedef struct zext_send_wait_report_t {
  size_t struct_size; /* set by the program */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  uint64_t messages_lost; /* the number zext_session_get_counts reports under
                           * this name (zext/links.h), read as the call ends */
  uint64_t messages_not_taken; /* since the open: messages a link or a group
                                * wrote that a receiver that tells did not take,
                                * once for each such receiver: lost on the way of
                                * a datagram, or not told of as the receiver
                                * ended, and then perhaps taken */
  uint32_t receivers_waiting;  /* that the call left waiting; a group is one for
                                * WRITTEN, and each member one for TAKEN */
  uint32_t receivers_not_told; /* that do not tell TAKEN; 0 for WRITTEN */
} zext_send_wait_report_t;

#if defined(ZEXT_FEATURE_SEND_WAIT) && ZEXT_FEATURE_SEND_WAIT == 1
/* Waits until what session was handed before this call got as far as options
 * says, for options->timeout_ms at most, and writes what it came to to report,
 * which may be NULL: the wait and each answer are told above.
 * Since revision @abi-revision(send-wait). Requires: send-wait. Stable. */
ZEXT_API z_result_t ZEXT_CALL zext_session_send_wait(
    const z_loaned_session_t *session, const zext_send_wait_options_t *options,
    zext_send_wait_report_t *report);
#endif

/* ================================================ pointer types of the functions */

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
typedef bool (ZEXT_CALL *zext_pfn_locality_allows_local_t)(
    z_locality_t locality);
typedef bool (ZEXT_CALL *zext_pfn_locality_allows_remote_t)(
    z_locality_t locality);
typedef z_result_t (ZEXT_CALL *zext_pfn_encoding_get_parts_t)(
    const z_loaned_encoding_t *encoding, zext_encoding_parts_t *out);
typedef const char *(ZEXT_CALL *zext_pfn_encoding_name_t)(
    const z_loaned_encoding_t *encoding);
typedef void (ZEXT_CALL *zext_pfn_put_options_default_t)(
    zext_put_options_t *options);
typedef void (ZEXT_CALL *zext_pfn_delete_options_default_t)(
    zext_delete_options_t *options);
typedef void (ZEXT_CALL *zext_pfn_publisher_put_options_default_t)(
    zext_publisher_put_options_t *options);
typedef void (ZEXT_CALL *zext_pfn_publisher_delete_options_default_t)(
    zext_publisher_delete_options_t *options);
typedef z_result_t (ZEXT_CALL *zext_pfn_put_t)(
    const z_loaned_session_t *session, const z_loaned_keyexpr_t *keyexpr,
    z_moved_bytes_t *payload, const z_put_options_t *options,
    const zext_put_options_t *ext);
typedef z_result_t (ZEXT_CALL *zext_pfn_delete_t)(
    const z_loaned_session_t *session, const z_loaned_keyexpr_t *keyexpr,
    const z_delete_options_t *options, const zext_delete_options_t *ext);
typedef z_result_t (ZEXT_CALL *zext_pfn_publisher_put_t)(
    const z_loaned_publisher_t *publisher, z_moved_bytes_t *payload,
    const z_publisher_put_options_t *options,
    const zext_publisher_put_options_t *ext);
typedef z_result_t (ZEXT_CALL *zext_pfn_publisher_delete_t)(
    const z_loaned_publisher_t *publisher,
    const z_publisher_delete_options_t *options,
    const zext_publisher_delete_options_t *ext);
typedef void (ZEXT_CALL *zext_pfn_publisher_options_default_t)(
    zext_publisher_options_t *options);
typedef z_result_t (ZEXT_CALL *zext_pfn_declare_publisher_t)(
    const z_loaned_session_t *session, z_owned_publisher_t *publisher,
    const z_loaned_keyexpr_t *keyexpr, const z_publisher_options_t *options,
    const zext_publisher_options_t *ext);
typedef z_result_t (ZEXT_CALL *zext_pfn_publisher_get_settings_t)(
    const z_loaned_publisher_t *publisher, zext_publisher_settings_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_publisher_set_settings_t)(
    const z_loaned_publisher_t *publisher,
    const zext_publisher_settings_t *settings);
typedef z_result_t (ZEXT_CALL *zext_pfn_publisher_get_encoding_t)(
    const z_loaned_publisher_t *publisher, zext_encoding_parts_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_publisher_set_metadata_t)(
    const z_loaned_publisher_t *publisher,
    const zext_publisher_metadata_t *metadata);
typedef z_result_t (ZEXT_CALL *zext_pfn_publisher_get_metadata_t)(
    const z_loaned_publisher_t *publisher, zext_publisher_metadata_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_publisher_get_capacity_t)(
    const z_loaned_publisher_t *publisher, zext_publisher_capacity_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_session_send_wait_t)(
    const z_loaned_session_t *session, const zext_send_wait_options_t *options,
    zext_send_wait_report_t *report);

#ifdef __cplusplus
}
#endif

#endif /* INCLUDE_ZEXT_PUBLICATION_H */
