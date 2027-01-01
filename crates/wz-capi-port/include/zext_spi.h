/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * zext_spi.h -- the interface between this library's core and a library of
 * the functions of the additional features built apart from it. Such a library
 * includes this header after zenoh-pico.h; a program does not, and zext.h
 * does not include it, since a program is party to the ABI major and the
 * revision of zext/version.h alone.
 *
 * What the functions of the additional features (end-to-end protection,
 * reception supervision, instance keys, the replay cache, the message
 * catalog, transfer endpoints) ask of the library beyond the drop-in API:
 * those functions reach a session through the drop-in API and these functions
 * only, so a library of those features built apart from this one calls the
 * same. Requires: any of those capabilities, without which the library has
 * none of these functions; zext_interface_session_facts also what reads it,
 * the query plane or a transfer endpoint's binding to a session,
 * zext_interface_declare_history_queryable,
 * zext_interface_after_answer,
 * zext_interface_tell_subscriber_first and
 * zext_interface_cancellation_token_new the replay cache, the
 * zext_interface_time_base_* functions the time base,
 * zext_interface_warn the log handed to a program's sink and a transfer
 * endpoint, and zext_interface_call the record of why a call failed.
 *
 * Each struct but zext_after_answer_t and zext_after_answer_link_t, whose
 * sizes are fixed for good, is
 * sized (zext.h, SIZED STRUCTS): the caller sets struct_size to the size of
 * the struct it was compiled with; the library refuses a struct_size short of
 * the struct's base with Z_EINVAL and writes nothing, and otherwise writes the
 * fields struct_size covers and sets it to the bytes it wrote, so a field added
 * later is read only where the struct_size written covers it. Nothing one side
 * allocates is freed by the other.
 *
 * ONE LIBRARY OR TWO. The functions of the additional features are in this
 * library (the default build) or in a library of their own beside it, built
 * from the same sources and the same feature list: the core and the
 * additional library, which reaches the core through the drop-in API and this
 * interface only. A program is written the same for both: it links the one
 * library, or the two. Across the two, a handle is opaque to the side that
 * did not make it; what a library allocates, that library frees (a refusal
 * string an additional function writes is made by the core's z_string_* and
 * dropped by the program with the core's z_string_drop; storage the program
 * hands a function stays the program's); no object of a language runtime (a
 * FILE, a heap block of one C runtime to be freed by another)
 * crosses; and the version of the interface is asked, by the loader through
 * zext_interface_major_3 and at run time through zext_additional_interface.
 */

#ifndef ZEXT_SPI_H
#define ZEXT_SPI_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include "zext/api.h"
#include "zext/errors.h"
#include "zext/handles.h"
#include "zext/replay.h"
#include "zext/version.h"

#ifdef __cplusplus
extern "C" {
#endif

/* ================================================ constants */

/* The version of the extension interface (zext_interface_version,
 * zext_interface_major_3, zext_additional_interface). The major moves when a
 * function or a field changes meaning or goes, the minor when one is added,
 * a field always at the end of its struct: a caller written against major M
 * and minor N runs over a library of major M and minor N or later. */
#define ZEXT_INTERFACE_MAJOR 3
#define ZEXT_INTERFACE_MINOR 0

/* The role of a call zext_interface_call runs, since revision
 * @abi-revision(apart-doors-tell-their-cause). */
typedef uint8_t zext_interface_call_role_t;
/* the body is a call the program made */
#define ZEXT_INTERFACE_CALL_PROGRAM ((zext_interface_call_role_t)0)
/* the body is a step of the program's call */
#define ZEXT_INTERFACE_CALL_STEP ((zext_interface_call_role_t)1)
/* the body is a call whose answer is not the program's */
#define ZEXT_INTERFACE_CALL_ASIDE ((zext_interface_call_role_t)2)

/* awaits of zext_after_answer_t, what zext_interface_after_answer waits for
 * of a query. The values are plain literals, which an #if reads; their type
 * since revision @abi-revision(constant-types). */
typedef uint32_t zext_after_answer_awaits_t;
/* the end of its answer, its final gone */
#define ZEXT_AFTER_ANSWER_OVER 0u
/* room to go on with its answer, once a reply to it was refused for want of
 * it (ZEXT_ERR_TRANSPORT_TX_FAILED) */
#define ZEXT_AFTER_ANSWER_ROOM 1u
/* the end of its answer, left short: an error is told before its final */
#define ZEXT_AFTER_ANSWER_OVER_SHORT 2u
/* added to either end above, | or +: run puts what the caller held back for
 * the answer */
#define ZEXT_AFTER_ANSWER_PUTS 4u
/* set in awaits by the library as it runs either end above, where no final left
 * behind the whole answer, and cleared where one did */
#define ZEXT_AFTER_ANSWER_CUT 8u
/* added to either end above with ZEXT_AFTER_ANSWER_PUTS: after is the first
 * field of a zext_after_answer_link_t, which stands for the link the query came
 * by */
#define ZEXT_AFTER_ANSWER_LINK 16u
/* set by the library in the awaits of such a struct once the answer is over */
#define ZEXT_AFTER_ANSWER_ENDED 32u
/* alone in the awaits of such a struct, which then waits for nothing: the call
 * is a put of its publisher left to those that stand for links */
#define ZEXT_AFTER_ANSWER_LEFT 64u
/* alone in the awaits of such a struct, which then waits for nothing: the call
 * asks for one more run of the struct in its context */
#define ZEXT_AFTER_ANSWER_AGAIN 128u
/* alone in awaits: the after waits for nothing, and the call exchanges the query
 * its context names with the one query names. Since revision
 * @abi-revision(kept-queries-in-a-line). */
#define ZEXT_AFTER_ANSWER_LINE 512u

/* ================================================ types */

/* The version of the interface. 16 bytes on a 64-bit target, 8 on a 32-bit
 * one. */
typedef struct zext_interface_version_t {
    size_t struct_size;
    uint16_t major;
    uint16_t minor;
#if SIZE_MAX > 0xFFFFFFFFu
    uint8_t reserved[4]; /* zero */
#endif
} zext_interface_version_t;

/* What the library says of a session, a closed one included (closed is then
 * true): how many queries one querier of it may have in flight (0 for no
 * bound), how many frames one instance's ring of a replay cache made on it may
 * keep (REPLAY_DEPTH_MAX, 0 for no bound), its replay policies
 * (replay-reply-shape, replay-serve-holds-sends, replay-live-before-answer),
 * and what it can do, its policy and the build together:
 *   targeted_query             a get it asks may be addressed to one node
 *                              (targeted-query on, in a build whose domain of
 *                              it holds on)
 *   targeted_publication       a put it makes may be addressed to one node
 *                              (targeted-publication on)
 *   entity_link_restriction    an entity or a call of it may state a set of its
 *                              links (entity-link-restriction on, in a build
 *                              with switch-doors)
 *   publisher_admission_retry  a put of it may state a retry
 *                              (publisher-admission-retry on, in a build with
 *                              publish-retry that carries one out)
 *   link_peer_carried          the library carries the node at the far end of
 *                              the link each sample came over
 *                              (zext_sample_get_link_peer answers it)
 * A call that states what its flag says off is refused. targeted_publication
 * and link_peer_carried are written in a build with a transfer endpoint, the
 * function that reads them, and off in one without. 40 bytes on a 64-bit
 * target, 24 on a 32-bit one. Since revision
 * @abi-revision(facts-say-what-is-kept): this layout, with
 * entity_link_restriction and publisher_admission_retry. */
typedef struct zext_session_facts_t {
    size_t struct_size;
    size_t querier_max_pending_queries;
    size_t replay_depth_max;
    bool closed;
    zext_replay_shape_kind_t replay_reply_shape;
    bool replay_serve_holds_sends;
    zext_replay_live_t replay_live_before_answer;
    bool targeted_query;
    bool targeted_publication;
    bool entity_link_restriction;
    bool publisher_admission_retry;
    bool link_peer_carried;
    uint8_t reserved[sizeof(size_t) - 1]; /* zero */
} zext_session_facts_t;

/* What the library says of the process's runtime: the rows its limits lend
 * each machine a function of the additional features makes, how many messages
 * one message catalog may declare (MESSAGE_CATALOG_ENTRIES), how many
 * streams one reception supervisor may hold (E2E_SUPERVISED_STREAMS), how
 * many sender slots one receiving judge may keep (E2E_SENDER_SLOTS), how
 * many key fields and instances one instance keyer may name and tell apart
 * (INSTANCE_KEY_FIELDS, INSTANCES_PER_MESSAGE) and the deepest replay one
 * message of a message catalog may state (CATALOG_REPLAY_DEPTH_MAX). 56
 * bytes on a 64-bit target, 28 on a 32-bit one. */
typedef struct zext_runtime_facts_t {
    size_t struct_size;
    size_t message_catalog_entries;
    size_t e2e_supervised_streams;
    size_t e2e_sender_slots;
    size_t instance_key_fields;
    size_t instances_per_message;
    size_t catalog_replay_depth_max;
} zext_runtime_facts_t;

/* What zext_interface_after_answer runs, in the caller's memory: the caller
 * sets run, context and awaits and zeroes the rest, which is the library's
 * while it waits. It has no struct_size, for no field is ever added: the library keeps
 * a pointer to it where the caller laid it, and what needs more takes a struct
 * and a function of its own. 32 bytes on a 64-bit target, 20 on a 32-bit one. */
typedef struct zext_after_answer_t {
    void (ZEXT_CALL *run)(void *context);
    void *context;
    void *next;     /* zero, then the library's: the next that waits */
    uint32_t waits; /* zero, then the library's: the queries waited for,
                       a bit each */
    zext_after_answer_awaits_t awaits; /* ZEXT_AFTER_ANSWER_* */
} zext_after_answer_t;

/* What stands for the link a query came by, in the caller's memory: the caller
 * sets after, with ZEXT_AFTER_ANSWER_LINK in its awaits, and publisher, and
 * zeroes the rest. Its size is fixed as that of its first field is: 88 bytes on
 * a 64-bit target, 64 on a 32-bit one. */
typedef struct zext_after_answer_link_t {
    zext_after_answer_t after;
    const z_loaned_publisher_t *publisher; /* whose puts left to it pass the link
                                              over */
    uint64_t link;              /* written as it is taken: the link, by a number
                                   no other link of the session ever has. Of a
                                   put, its number, the caller's */
    void *report_or_thread; /* of a put, NULL or its zext_send_report_t, set as
                               for zext_publisher_put; otherwise zero, then the
                               library's: the thread its run is on */
    void *run_of;           /* zero, then the library's: its run under way */
    uint32_t filter;        /* zero, then the library's: the publisher's */
    uint32_t place;         /* zero, then the library's: the link's */
    uint32_t state;         /* zero, then the library's */
    uint32_t request;       /* zero, then the library's: the query's id */
    uint32_t passes_from;       /* the number of the first put that passes the
                                   link over, zero for none: the caller's */
    uint32_t gives_up;          /* how many of the values kept for the link go
                                   there no more, the caller's before it lets go:
                                   each counts once in messages_lost_this_life of
                                   the link, in however many puts it was to go */
} zext_after_answer_link_t;

/* ================================================ functions */

#if (defined(ZEXT_FEATURE_E2E_SENDER) && ZEXT_FEATURE_E2E_SENDER == 1) || \
    (defined(ZEXT_FEATURE_E2E_RECEIVER) && ZEXT_FEATURE_E2E_RECEIVER == 1) || \
    (defined(ZEXT_FEATURE_E2E_SUPERVISION) && \
    ZEXT_FEATURE_E2E_SUPERVISION == 1) || (defined(ZEXT_FEATURE_INSTANCE_KEY) && \
    ZEXT_FEATURE_INSTANCE_KEY == 1) || (defined(ZEXT_FEATURE_MESSAGE_CATALOG) && \
    ZEXT_FEATURE_MESSAGE_CATALOG == 1) || (defined(ZEXT_FEATURE_REPLAY_CACHE) && \
    ZEXT_FEATURE_REPLAY_CACHE == 1) || (defined(ZEXT_FEATURE_TRANSFER_ENDPOINT) && \
    ZEXT_FEATURE_TRANSFER_ENDPOINT == 1)
/* The version of the interface this library's core answers. Z_OK;
 * ZEXT_ERR_NULL for a NULL out; Z_EINVAL as above. */
ZEXT_API z_result_t ZEXT_CALL
zext_interface_version(zext_interface_version_t *out);

/* What the library says of the process's runtime. A function asks it when it
 * makes a machine, so the process's limits are taken from then on
 * (zext_runtime_limits_apply_document). Z_OK; ZEXT_ERR_NULL for a NULL out;
 * Z_EINVAL as above, nothing taken. */
ZEXT_API z_result_t ZEXT_CALL
zext_interface_runtime_facts(zext_runtime_facts_t *out);

/* Where the bytes of a payload of one piece are, in place: the view is the
 * whole payload, copied from nothing and valid while the loan is; an empty
 * payload is a length of 0.
 *
 * Z_OK; ZEXT_ERR_NULL for a NULL data or len, and for a NULL payload or the
 * gravestone; since revision @abi-revision(tb2a-payload-pieces), Z_EINVAL for
 * a payload of more than one piece, which a writer's appends make, as
 * z_bytes_get_contiguous_view answers it; each with *data NULL and *len 0. */
ZEXT_API z_result_t ZEXT_CALL
zext_interface_bytes_view(const z_loaned_bytes_t *bytes, const uint8_t **data,
                          size_t *len);

/* Run body(context) on the calling thread as one of the program's callbacks:
 * a call of this library that waits for the program's callbacks to finish
 * (an undeclare, a close) and is made from inside body returns without
 * waiting, as it does from a callback the library runs itself, since the
 * wait would be for the callback that is waiting.
 *
 * Z_OK once body returned; ZEXT_ERR_NULL for a NULL body, which runs nothing.
 * Every thread is marked, however many run callbacks at once, so no body is
 * refused. */
ZEXT_API z_result_t ZEXT_CALL
zext_interface_run_in_callback(void (ZEXT_CALL *body)(void *context),
                               void *context);

/* Run body(context) on the calling thread as one role of a call, for the
 * record of why a call failed (zext_call_get_cause), which is the core's: a
 * library built apart from it runs the body of each of its own functions so,
 * and each call of the core a function of it makes. body runs once.
 *
 *   ZEXT_INTERFACE_CALL_PROGRAM  body is a call the program made: an error it
 *                                answers is the thread's last failure, counted
 *                                once, with the reason a step inside it gave
 *                                for the same code
 *   ZEXT_INTERFACE_CALL_STEP     body calls a function of the core as a step
 *                                of the program's call: a refusal is no
 *                                failure of its own, and its reason is told
 *                                where the program's call answers its code
 *   ZEXT_INTERFACE_CALL_ASIDE    body calls a function of the core whose
 *                                answer is not the program's: a refusal leaves
 *                                the record as it was
 *
 * What body answered, as it is. ZEXT_ERR_NULL for a NULL body and Z_EINVAL for
 * a role that is none of these, each a refusal of the program's call that runs
 * nothing. In a build with ZEXT_FEATURE_CALL_CAUSE. Since revision
 * @abi-revision(apart-doors-tell-their-cause). */
#if defined(ZEXT_FEATURE_CALL_CAUSE) && ZEXT_FEATURE_CALL_CAUSE == 1
ZEXT_API z_result_t ZEXT_CALL
zext_interface_call(zext_interface_call_role_t role,
                    z_result_t (ZEXT_CALL *body)(void *context), void *context);

/* Z_EINVAL, for a function over len bytes of the program's of which it takes
 * need to answer: zext_call_get_cause then tells of the call that answers it
 * ZEXT_CAUSE_SHORT_STORAGE and how many bytes the storage lacks. Asked in the
 * body zext_interface_call runs as ZEXT_INTERFACE_CALL_PROGRAM, and no failure
 * of its own. In a build with ZEXT_FEATURE_CALL_CAUSE. Since revision
 * @abi-revision(apart-doors-tell-their-cause). */
ZEXT_API z_result_t ZEXT_CALL zext_interface_short_storage(size_t need,
                                                           size_t len);
#endif

/* Write the len bytes at text, UTF-8, to the log of this library as a warning,
 * as the library writes one of its own: the sink of zext_log_set_callback is
 * handed it where the level of the log reaches warnings. A library built apart
 * from this one has no log a program gives a sink.
 *
 * Z_OK, whether or not the level reaches it; ZEXT_ERR_NULL for a NULL text and
 * Z_EINVAL for bytes that are not UTF-8, which write nothing. In a build with
 * ZEXT_FEATURE_LOG_SINK and ZEXT_FEATURE_TRANSFER_ENDPOINT. Since revision
 * @abi-revision(apart-endpoint-warns-in-the-log). */
#if defined(ZEXT_FEATURE_LOG_SINK) && ZEXT_FEATURE_LOG_SINK == 1 && \
    defined(ZEXT_FEATURE_TRANSFER_ENDPOINT) && ZEXT_FEATURE_TRANSFER_ENDPOINT == 1
ZEXT_API z_result_t ZEXT_CALL zext_interface_warn(const char *text, size_t len);
#endif

/* The major version, as the name of a function that answers it: a library of
 * the additional features built apart from this one calls it, so the system's
 * loader does not load that library over a library of another major version,
 * whose function has another name. */
ZEXT_API uint16_t ZEXT_CALL zext_interface_major_3(void);

/* The version of the extension interface the functions of the additional
 * features were built against, written into out (struct_size set as above),
 * compared with the version this library's core answers. Present in whichever
 * library holds the functions.
 *
 * Z_OK when the core answers the same major version and the same or a later
 * minor one; ZEXT_ERR_UNSUPPORTED when it does not, out written all the same
 * with the version the functions need; ZEXT_ERR_NULL for a NULL out; Z_EINVAL
 * for a struct_size short of the base, nothing written. */
ZEXT_API z_result_t ZEXT_CALL
zext_additional_interface(zext_interface_version_t *out);

/* What the library says of a session. Z_OK; ZEXT_ERR_NULL for a NULL out, a
 * NULL session or the gravestone; Z_EINVAL as above, nothing written. */
#if (defined(Z_FEATURE_QUERY) && Z_FEATURE_QUERY == 1) || \
    (defined(ZEXT_FEATURE_TRANSFER_ENDPOINT) && \
    ZEXT_FEATURE_TRANSFER_ENDPOINT == 1 && \
    defined(ZEXT_FEATURE_PUBLICATION_OPTIONS) && \
    ZEXT_FEATURE_PUBLICATION_OPTIONS == 1 && defined(ZEXT_FEATURE_LINK_PEER) && \
    ZEXT_FEATURE_LINK_PEER == 1 && defined(Z_FEATURE_CONNECTIVITY) && \
    Z_FEATURE_CONNECTIVITY == 1)
ZEXT_API z_result_t ZEXT_CALL
zext_interface_session_facts(const z_loaned_session_t *session,
                             zext_session_facts_t *out);
#endif

/* Whether a session takes what the functions of the replay cache and of the
 * transfer sender do, asked before they do it: Z_OK, or ZEXT_ERR_BEHAVIOUR_UNNAMED for a
 * session opened by zext_open_named without that behaviour (histories,
 * transfers). A NULL or closed loan is answered Z_OK, as the function itself
 * refuses it. The publisher's form answers inside a callback of a link what
 * every function that cannot wait answers there. */
#if defined(ZEXT_FEATURE_REPLAY_CACHE) && ZEXT_FEATURE_REPLAY_CACHE == 1
ZEXT_API z_result_t ZEXT_CALL
zext_interface_admits_histories(const z_loaned_session_t *session);
#endif
#if defined(ZEXT_FEATURE_TRANSFER_SENDER) && ZEXT_FEATURE_TRANSFER_SENDER == 1
ZEXT_API z_result_t ZEXT_CALL
zext_interface_admits_transfers(const z_loaned_publisher_t *publisher);
#endif
/* zext_interface_admits_histories for the transfers of an endpoint that binds to
 * the session. */
#if defined(ZEXT_FEATURE_TRANSFER_ENDPOINT) && \
    ZEXT_FEATURE_TRANSFER_ENDPOINT == 1 && \
    defined(ZEXT_FEATURE_PUBLICATION_OPTIONS) && \
    ZEXT_FEATURE_PUBLICATION_OPTIONS == 1 && defined(ZEXT_FEATURE_LINK_PEER) && \
    ZEXT_FEATURE_LINK_PEER == 1 && defined(Z_FEATURE_CONNECTIVITY) && \
    Z_FEATURE_CONNECTIVITY == 1
ZEXT_API z_result_t ZEXT_CALL
zext_interface_admits_bindings(const z_loaned_session_t *session);
#endif

/* z_declare_queryable, but as a history cache's (a replay publisher's): the
 * queryable's row is one the session's open kept for caches
 * (MAX_HISTORY_QUERYABLES) while the session's share of them has one, and
 * otherwise one of MAX_QUERYABLES, as an application's queryable takes.
 * Answers, and consumes callback, as z_declare_queryable does. */
#if defined(ZEXT_FEATURE_REPLAY_CACHE) && ZEXT_FEATURE_REPLAY_CACHE == 1
ZEXT_API z_result_t ZEXT_CALL zext_interface_declare_history_queryable(
    const z_loaned_session_t *session, z_owned_queryable_t *queryable,
    const z_loaned_keyexpr_t *keyexpr, z_moved_closure_query_t *callback,
    const z_queryable_options_t *options);
#endif

/* Runs after->run(after->context) when the answer to query is over: its
 * callbacks have returned, no copy of it is kept, and its final has left for
 * the link, so what run sends is behind that final. It runs on the thread
 * that ended the answer or found it over, as a callback of the program's is
 * run, and a session closed first runs it as it closes. Several may wait for
 * one query, in no stated order, and one for several queries of one session,
 * run once for each; the library allocates nothing. after stays where it is,
 * written by no one else, until it has run for each query it was taken for,
 * and run may free it then; query is read in the call alone.
 *
 * after->awaits may name another end of the wait. Under
 * ZEXT_AFTER_ANSWER_ROOM, asked once a reply to query was refused for want of
 * room, run comes once the session looked at the query's link again and sent
 * what it held for it: the caller makes that reply again, and asks again where
 * it is refused. It comes too once the answer is over. ZEXT_ERR_ENTITY_UNKNOWN
 * says that no room is told of any more: the answer is over, or its link is
 * gone. While one waits so, no clock ends what that link is owed, however long
 * its peer takes nothing: the link's lease alone does.
 * Under ZEXT_AFTER_ANSWER_OVER_SHORT the answer takes no reply from here, whether or not after is taken for it: whoever asked is told
 * an error and then the final, each once the link has room, so it does not take
 * the answer for whole. No final leaves where the link or the session ended
 * first.
 *
 * Either end may have ZEXT_AFTER_ANSWER_PUTS added: run
 * puts what the caller held back for the answer. A put it makes on its own
 * thread waits for no room, and is not dropped for want of it whatever its
 * congestion control: it goes to each link that has room, and answers
 * ZEXT_ERR_BUSY where one had none, as does every put of the run after it,
 * which is sent nowhere. run then returns, after stands, and run comes once
 * more when the session looked at that link again, or it is gone: it makes the
 * same put again first, which goes only to the links that did not take it, and
 * answers ZEXT_ERR_BUSY again where there is no room yet. Any other answer is
 * that of a put made outside run, and ends the put. A put past the 16th of a run
 * answers ZEXT_ERR_BUSY too, though every link has room, so that a run with ever
 * more to put holds up nothing the session reads: run comes once more when the
 * session looked at one of its links, and that put then goes as any other. The
 * report of a put so answered (zext_send_report_t) tells the two apart, since
 * revision @abi-revision(report-of-a-put-that-comes-again): ZEXT_SEND_DROPPED
 * where a link had no room for it, whatever others took it, and
 * ZEXT_SEND_REFUSED where no link was asked to take it. One
 * such after of a session has its turn at a time, until it is through; as the
 * session closes each runs once, its puts refused. Where every put waits for room in its call, one made
 * in run waits there instead, and none is answered so.
 *
 * The run of an end is told how the answer went: awaits
 * has ZEXT_AFTER_ANSWER_CUT set as run is called where no final left behind the
 * whole answer (it was left short, or its link or its session ended first), and
 * has it cleared where one did. A run with ZEXT_AFTER_ANSWER_PUTS reads it, by
 * an atomic load of the word: no other run changes it meanwhile.
 *
 * An end with ZEXT_AFTER_ANSWER_PUTS may have
 * ZEXT_AFTER_ANSWER_LINK added, where after is the first field of a
 * zext_after_answer_link_t. It stands for the link query came by from the
 * moment it is taken, link then holding that link's number, until it is let go
 * of. While it stands, a put of its publisher made outside its run, left to it
 * (ZEXT_AFTER_ANSWER_LEFT) and of a number at or past its passes_from passes
 * that link over: the link is neither counted nor waited for, and the put goes everywhere else as ever, Z_OK where nothing
 * else is left. Every other put goes to that link as ever, one of that publisher
 * by z_publisher_put among them. A put of its publisher made by its run goes to that link
 * alone, where a put made outside a run would go there: to no other link, no
 * group and no subscriber of the session. It waits for no room and is not
 * dropped for want of it, and answers ZEXT_ERR_BUSY where there is none, as does
 * every one of the run after it; run then returns, and comes again once the
 * session looked at the link again, first making the same put again. So does one
 * past the 16th put of a run, though its link has room, so that a run with ever
 * more to put holds up nothing the session reads: made again in the same run
 * that put is sent, and 15 after it. None of
 * them holds the turn of another up, and none counts to the 32 queries below.
 *
 * It runs: once the answer is over, awaits then having ZEXT_AFTER_ANSWER_ENDED
 * set from there on, with ZEXT_AFTER_ANSWER_CUT as said above; once more after
 * each ZEXT_ERR_BUSY; whenever it is asked to; and a last time once the link or
 * the session is gone, both bits set, ZEXT_AFTER_ANSWER_LINK cleared by the
 * library and its puts refused, after which the library lets go of it by itself
 * and touches it no more. No two runs of one are under way at once.
 *
 * With ZEXT_AFTER_ANSWER_AGAIN alone in the awaits of a second struct and a NULL
 * query, the call asks for one more run of the struct that context points at,
 * made on this thread before it returns, or by whoever runs it now, or once its
 * link has room; publisher is read of the second struct, and nothing of the one
 * named, which may be let go of or stand for a later query meanwhile: that one
 * is run once more then. Nothing is kept of the second struct past the call.
 * With a query it is Z_EINVAL.
 *
 * A NULL query and a struct that was taken lets go of it, with
 * ZEXT_AFTER_ANSWER_LINK cleared in its awaits and the rest left as it is, and is
 * Z_EINVAL with the bit set: as it returns Z_OK the link is passed over no more for it, and
 * the library touches it no more. Made by its own run, on that run's thread,
 * it takes no lock and calls nothing of the program's, and what run puts after
 * is put as outside a run; made elsewhere it reads publisher as well, and
 * answers ZEXT_ERR_BUSY while another thread runs it, which leaves it as it is.
 * Either call answers ZEXT_ERR_ENTITY_UNKNOWN where the struct stands no more,
 * and the asking where its passes_from is zero yet, which runs nothing.
 * ZEXT_ERR_UNSUPPORTED, with link zero, refuses the link of a query no link
 * brought, one a session's router handed it among them.
 *
 * With ZEXT_AFTER_ANSWER_LEFT alone in awaits and a NULL query, the call is one
 * put of publisher: context is its moved payload (z_moved_bytes_t *), consumed
 * on every path, and run is not read. It is z_publisher_put with no options, and
 * answers as that does, but for the links that structs of publisher stand for
 * from its number on, which it passes over: the caller keeps what it puts for
 * them. Its number is in link, 32 bits of it, zero for one that passes none
 * over. It is at or past the passes_from of a struct where that is not zero and
 * no more than 2^31 - 1 below it, the numbers going round, and both name
 * publisher by one address, so callers that share a publisher each name it by a
 * loan of their own. The caller numbers a put and sets passes_from, by an atomic
 * store once the struct is taken and before its answer is over, under the one
 * lock it decides under which puts it keeps: a put before that number goes to
 * the link by itself, whenever it chose its links. The library keeps nothing of
 * the struct past the call. With a query, or a number past 32 bits, it is
 * Z_EINVAL, and nothing is put.
 *
 * With ZEXT_AFTER_ANSWER_LINE alone in awaits, the call exchanges the value of
 * the owned query context points at (z_owned_query_t *) with the one query, the
 * loan of a query kept (z_query_clone), names for who keeps it: none at first,
 * the gravestone. run is not read. What a query names is a name and no hold:
 * nothing is cloned or dropped by the call. The queries a caller keeps waiting
 * are so a line of any length with no storage of its own. The caller alone has
 * query kept, and reads nothing of it from naming another by it until it has
 * taken that name back. ZEXT_ERR_NULL for a NULL query or context, and Z_EINVAL
 * for a query lent to a callback and not kept. Since revision
 * @abi-revision(kept-queries-in-a-line).
 *
 * Z_OK when it is to run for query. Otherwise it never does, and what after
 * waits for besides stays: ZEXT_ERR_NULL for a NULL query, after or run;
 * ZEXT_ERR_GENERIC for a query no session answers; ZEXT_ERR_SESSION_CLOSED;
 * ZEXT_ERR_ENTITY_UNKNOWN for a query whose answer is over already; Z_EINVAL
 * where after waits for query already or its awaits names nothing;
 * ZEXT_ERR_BUSY where 32 other queries of the session are waited for, and awaits
 * is not ZEXT_AFTER_ANSWER_ROOM: such an after stands past them, once for all
 * the queries it is so taken for and Z_EINVAL for one more, and runs once the
 * session looked at a link that lacked room, or as the session closes. Its run
 * asks again of each answer it goes on with, as after any.
 *
 * ZEXT_AFTER_ANSWER_ROOM with ZEXT_AFTER_ANSWER_PUTS added waits for the room of
 * what its run puts and for nothing of query, which names the session: its
 * answer may be over, and it counts to no 32. It runs once, as soon as no other
 * after with ZEXT_AFTER_ANSWER_PUTS has the turn, on this thread before the call
 * returns where none has it, and its puts and its coming again are those said of
 * that above: for what was held back for an answer whose end the session was not
 * to run anything behind. It is Z_EINVAL while a run it was taken for is yet to
 * begin. */
#if defined(ZEXT_FEATURE_REPLAY_CACHE) && ZEXT_FEATURE_REPLAY_CACHE == 1
ZEXT_API z_result_t ZEXT_CALL zext_interface_after_answer(
    const z_loaned_query_t *query, zext_after_answer_t *after);
#endif

/* A fresh cancellation token for the gets a function of the additional
 * features asks of its own, as z_cancellation_token_new makes one, but none of
 * the tokens the program's pools state for itself (cancellation_tokens of
 * zext_object_pool_counts_t). The functions of the drop-in API clone it, move
 * it into a get's options, cancel it and drop it.
 *
 * Z_OK; ZEXT_ERR_NULL for a NULL token; ZEXT_ERR_SYSTEM_OUT_OF_MEMORY where the
 * library's heap has no room for it, with token the null state. Since revision
 * @abi-revision(apart-doors-end-their-gets). */
#if defined(ZEXT_FEATURE_REPLAY_CACHE) && ZEXT_FEATURE_REPLAY_CACHE == 1
ZEXT_API z_result_t ZEXT_CALL
zext_interface_cancellation_token_new(z_owned_cancellation_token_t *token);
#endif

/* Tells every link of the subscriber's session that is up, and that the
 * subscriber's links admit, the subscriber's declaration ahead of whatever
 * else the link is owed, where it is not told it yet: a session that paces
 * the declarations it tells a new link would tell it in its turn, after a
 * query the same link is sent. What the session sends a link with no room
 * for the declaration waits behind it, a query among them.
 *
 * Z_OK, where every link knows it already or none is up too; ZEXT_ERR_NULL
 * for a NULL subscriber or the gravestone; ZEXT_ERR_ENTITY_UNKNOWN for one
 * whose declaration no longer stands; ZEXT_ERR_SESSION_CLOSED;
 * ZEXT_ERR_UNSUPPORTED for a session that tells nothing ahead. */
#if defined(ZEXT_FEATURE_REPLAY_CACHE) && ZEXT_FEATURE_REPLAY_CACHE == 1
ZEXT_API z_result_t ZEXT_CALL zext_interface_tell_subscriber_first(
    const z_loaned_subscriber_t *subscriber);
#endif

/* The time base the program lent a function, as the functions of the
 * additional features keep it. zext_interface_time_base_hold writes out
 * another hold of time_base, which the caller ends with zext_time_base_drop,
 * so a function that keeps its deadlines by the time base holds it for as long
 * as it lives, as a config and a session do. zext_interface_time_base_now_ms32
 * writes the time base's reading now as whole milliseconds in 32 bits that
 * wrap, the form a function that compares its deadlines by wrapping difference
 * keeps, derived by the core from the program's nanoseconds.
 *
 * Z_OK; ZEXT_ERR_NULL for a NULL out, a NULL time base or a dropped one, with
 * out the gravestone (hold) or nothing written (now_ms32). */
#if defined(ZEXT_FEATURE_TIME_BASE) && ZEXT_FEATURE_TIME_BASE == 1
ZEXT_API z_result_t ZEXT_CALL
zext_interface_time_base_hold(const zext_loaned_time_base_t *time_base,
                              zext_owned_time_base_t *out);
ZEXT_API z_result_t ZEXT_CALL
zext_interface_time_base_now_ms32(const zext_loaned_time_base_t *time_base,
                                  uint32_t *out);
#endif

/* The time base's reading now as whole milliseconds in 64 bits, the form a
 * function that keeps its times as one count from the time base's origin
 * reads, derived by the core from the program's nanoseconds as the 32-bit
 * reading is. In a build with a transfer endpoint, whose binding to a session
 * keeps its times so. Since revision
 * @abi-revision(transfer-binding-interface-reads).
 *
 * Z_OK; ZEXT_ERR_NULL for a NULL out, a NULL time base or a dropped one, with
 * nothing written. */
#if defined(ZEXT_FEATURE_TIME_BASE) && ZEXT_FEATURE_TIME_BASE == 1 && \
    defined(ZEXT_FEATURE_TRANSFER_ENDPOINT) && ZEXT_FEATURE_TRANSFER_ENDPOINT == 1
ZEXT_API z_result_t ZEXT_CALL
zext_interface_time_base_now_ms64(const zext_loaned_time_base_t *time_base,
                                  uint64_t *out);
#endif
#endif /* a capability of the additional features */

/* ================================================ function types
 *
 * The type of each function above, for a library that looks the function up in
 * the core it loads itself (GetProcAddress, dlsym): declared in every build,
 * as a type is. Since revision @abi-revision(zext-final-form). */
typedef z_result_t (ZEXT_CALL *zext_pfn_interface_version_t)(
    zext_interface_version_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_interface_session_facts_t)(
    const z_loaned_session_t *session, zext_session_facts_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_interface_runtime_facts_t)(
    zext_runtime_facts_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_interface_bytes_view_t)(
    const z_loaned_bytes_t *bytes, const uint8_t **data, size_t *len);
typedef z_result_t (ZEXT_CALL *zext_pfn_interface_run_in_callback_t)(
    void (ZEXT_CALL *body)(void *context), void *context);
typedef z_result_t (ZEXT_CALL *zext_pfn_interface_call_t)(
    zext_interface_call_role_t role,
    z_result_t (ZEXT_CALL *body)(void *context), void *context);
typedef z_result_t (ZEXT_CALL *zext_pfn_interface_short_storage_t)(size_t need,
                                                                   size_t len);
typedef z_result_t (ZEXT_CALL *zext_pfn_interface_warn_t)(const char *text,
                                                          size_t len);
typedef z_result_t (ZEXT_CALL *zext_pfn_interface_declare_history_queryable_t)(
    const z_loaned_session_t *session, z_owned_queryable_t *queryable,
    const z_loaned_keyexpr_t *keyexpr, z_moved_closure_query_t *callback,
    const z_queryable_options_t *options);
typedef z_result_t (ZEXT_CALL *zext_pfn_interface_tell_subscriber_first_t)(
    const z_loaned_subscriber_t *subscriber);
typedef z_result_t (ZEXT_CALL *zext_pfn_interface_cancellation_token_new_t)(
    z_owned_cancellation_token_t *token);
typedef z_result_t (ZEXT_CALL *zext_pfn_interface_after_answer_t)(
    const z_loaned_query_t *query, zext_after_answer_t *after);
typedef z_result_t (ZEXT_CALL *zext_pfn_interface_time_base_hold_t)(
    const zext_loaned_time_base_t *time_base, zext_owned_time_base_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_interface_time_base_now_ms32_t)(
    const zext_loaned_time_base_t *time_base, uint32_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_interface_time_base_now_ms64_t)(
    const zext_loaned_time_base_t *time_base, uint64_t *out);
typedef uint16_t (ZEXT_CALL *zext_pfn_interface_major_3_t)(void);
typedef z_result_t (ZEXT_CALL *zext_pfn_additional_interface_t)(
    zext_interface_version_t *out);

#ifdef __cplusplus
}
#endif

#endif /* ZEXT_SPI_H */
