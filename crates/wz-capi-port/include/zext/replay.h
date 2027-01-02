/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * zext/replay.h -- the replay cache: what each publisher of a message last
 * sent, for a subscriber that arrives later.
 *
 * Part of zext.h, whose opening comment states the rules every declaration
 * here follows; a program includes zext.h after zenoh-pico.h.
 */

#ifndef INCLUDE_ZEXT_REPLAY_H
#define INCLUDE_ZEXT_REPLAY_H

#include "api.h"
#include "errors.h"
#include "e2e.h"

#ifdef __cplusplus
extern "C" {
#endif

/* ================================================ constants */

/* What a frame a publisher puts is (zext_replay_publisher_put's kind). */
typedef uint8_t zext_replay_kind_t;
#define ZEXT_REPLAY_SEND_PERIODIC ((zext_replay_kind_t)0)
#define ZEXT_REPLAY_SEND_EVENT ((zext_replay_kind_t)1)

/* What a put did (zext_replay_publisher_put's dispatch). */
typedef uint8_t zext_replay_dispatch_t;
#define ZEXT_REPLAY_SENT ((zext_replay_dispatch_t)0)
#define ZEXT_REPLAY_HELD ((zext_replay_dispatch_t)1)
/* the instance's earlier held frame will not go out */
#define ZEXT_REPLAY_HELD_REPLACED ((zext_replay_dispatch_t)2)
#define ZEXT_REPLAY_DEFERRED ((zext_replay_dispatch_t)3)
/* the queue gave up its oldest */
#define ZEXT_REPLAY_DEFERRED_OVERWROTE ((zext_replay_dispatch_t)4)

/* Where a publisher's cache stands (zext_replay_publisher_get_phase). */
typedef uint8_t zext_replay_serving_phase_t;
#define ZEXT_REPLAY_SERVING_IDLE ((zext_replay_serving_phase_t)0)
#define ZEXT_REPLAY_SERVING_ANSWERING ((zext_replay_serving_phase_t)1)
#define ZEXT_REPLAY_SERVING_RELEASING ((zext_replay_serving_phase_t)2)

/* Where a subscriber's round stands (zext_replay_subscriber_get_phase): its
 * numbers mean nothing of a publisher's cache. */
typedef uint8_t zext_replay_round_phase_t;
#define ZEXT_REPLAY_ROUND_IDLE ((zext_replay_round_phase_t)0)
#define ZEXT_REPLAY_ROUND_ASKING ((zext_replay_round_phase_t)1)
#define ZEXT_REPLAY_ROUND_ANSWERING ((zext_replay_round_phase_t)2)
#define ZEXT_REPLAY_ROUND_ABANDONED ((zext_replay_round_phase_t)3)
#define ZEXT_REPLAY_ROUND_LIVE ((zext_replay_round_phase_t)4)

/* How a session answers a replay query: its replay-reply-shape policy. */
typedef uint8_t zext_replay_shape_kind_t;
/* one reply per frame */
#define ZEXT_REPLAY_SHAPE_FRAME_PER_SAMPLE ((zext_replay_shape_kind_t)0)
/* a frame as its pieces */
#define ZEXT_REPLAY_SHAPE_SEGMENTED ((zext_replay_shape_kind_t)1)

/* What a subscriber does with the live samples before its first round is
 * over: its session's replay-live-before-answer policy. */
typedef uint8_t zext_replay_live_t;
/* live samples as they come */
#define ZEXT_REPLAY_LIVE_DELIVER ((zext_replay_live_t)0)
/* after the first round */
#define ZEXT_REPLAY_LIVE_HOLD_BACK ((zext_replay_live_t)1)

/* ================================================ the replay cache
 *
 * What each publisher of a message last sent, for a subscriber that arrives
 * later. Requires: replay-cache. Stable.
 *
 * THE PUBLISHER keeps a ring of depth frames per instance of the message, in
 * the program's storage, each frame exactly as it was sent (a protection
 * header included), recorded before it is put and whether or not the put
 * succeeds. Serving declares a queryable on the message's key followed by the
 * program's suffix, which answers a query with every frame of every ring in
 * ascending (time, instance, sequence) order, as the rings stood when the
 * answer began, then the final; an empty cache answers the final only. Under
 * the session's replay-reply-shape policy segmented, each frame is answered as
 * the pieces of a segment profile, every frame under the next transfer number.
 * A put made while a link is answered goes to every other link at once, and to
 * that link behind the answer, oldest first, each value once, whatever the
 * congestion control of the publisher: a link that takes nothing holds up its
 * own values alone, and no put waits for it. Under replay-serve-holds-sends on
 * what a link is so owed is a periodic frame of each instance, the latest, and
 * the last max(1, depth/2) events; one more gives up that link's oldest, but for
 * one that began to go out. With the policy off it is every frame the storage
 * keeps. A link lost meanwhile is owed nothing more. What a link was to have and
 * has not is told by the counts here, or, given up as the cache was dropped, by
 * messages_lost_this_life of the link (zext/links.h), which the session's
 * messages_lost keeps once the link is gone (zext_session_get_counts); its
 * bytes_unacknowledged is what a stream had taken as its link ended and may not
 * have arrived. No count has a put made while no link stood, which is in the
 * cache alone, nor what a peer's host took and its program did not read. A link
 * is owed its puts so for as many queries answered at once as the storage keeps
 * links apart for: 4 at least and 32 at most, more the longer frame_max is and
 * the more instances and depth there are; for up to 32 of one session, every
 * publisher of it counted together; and for a query whose link the session can
 * tell apart. For one past them, or one a router of the session brought, the
 * policy holds the puts for every link until its answer is over, and off puts
 * them as any put is. A put under way in one thread as another's query is
 * answered may be in the answer and come live as well, once.
 * An answer longer than its link takes at once goes on past the query's
 * callback, each time the session has room again. Up to 32 go on side by side,
 * each at the pace of its own link: a peer that stops reading holds up its own
 * answers and no other's. A query that comes while 32 of a publisher's go on
 * waits until one of them is over, behind those that wait already, and is
 * answered as one that comes then: what is put meanwhile goes out live and is in
 * its answer. A final says that every frame of the answer went
 * before it, but behind an error reply, which ends an answer that cannot be
 * finished: the cache was dropped, the session had no memory left to keep the
 * query in, or the program
 * recorded so much since the answer began that the storage, which keeps the
 * frames an answer has yet to send, had no place for one more; the answer
 * furthest behind is cut then. An answer waits for its link for as long as that
 * lives, and no clock cuts it. That error and the final behind it wait for the link's room as
 * long as the link lives, so whoever asked is told; no final leaves only where
 * the link or the session ended first. answers_short of the counts tells how
 * many answers were cut either way.
 *
 * THE SUBSCRIBER subscribes to the key, watches the session's peers for a
 * queryable declared on the suffixed key, and asks each such publisher each
 * time it appears (addressed to it under the targeted-query policy, otherwise
 * of every node answering the key), at most max_in_flight at once: one whose
 * link was lost appears again as the link comes back, and is asked again for
 * what it sent meanwhile. The link to it is told the subscriber first, at
 * whatever pace the session tells its declarations, so what the publisher
 * puts after its answer reaches the subscriber. A publisher that only a
 * multicast group reaches never appears, as the members of a group are not
 * listened to (zext/routing.h): its live samples are heard, but no query is
 * made for what it sent before, which needs a unicast link to it. The replies
 * enter the receive path of the live samples: one receiving judge, which the
 * subscriber takes, judges both, and a reply that repeats the judge's baseline
 * frame, or is behind it by less than depth, is dropped. A round ends when
 * every query ended, or is abandoned when the progress deadline (from the last
 * reply) or the round deadline passes. One whose every query ended, one of them
 * answered with an error, refused by the session (which had no room for it,
 * among others) or cut by its close, brought a part of what the publishers hold
 * at most: it is abandoned too, once. Its publisher is asked again only as it
 * appears again. Under replay-live-before-answer hold-back, the live samples that arrive
 * before the first round is over are held in the program's store and handed on
 * after its replies; under deliver, as they arrive. A publisher whose queryable a
 * link held before the subscriber was made is asked all the same: the
 * declaration watch tells what each peer holds first.
 *
 * TIME is milliseconds: the program's own for a publisher's frames (it orders
 * an answer), and for a subscriber 32 bits that wrap, which the library
 * derives from the time base given in the options (zext/node.h), or reads
 * from its own monotonic clock when it gives none; the deadlines are judged
 * by zext_replay_subscriber_poll.
 *
 * THREADS. Each function runs under the object's lock. A subscriber's closure
 * runs inside that lock, one sample at a time in the order the judge saw them,
 * on the thread the session hands the sample to or the one that polls, so it
 * must not call a function of its own subscriber. Keep the session (and a
 * publisher's publisher) until the object is dropped. */

/* The shape of a publisher's cache, read under SIZED STRUCTS (zext.h): how
 * long a kept frame may be, how many frames are kept per instance and for how
 * many instances. */
typedef struct zext_replay_shape_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  size_t frame_max;   /* the longest frame kept, at least 1 */
  uint32_t depth;     /* frames per instance, 1 to REPLAY_DEPTH_MAX. It bounds
                         what waits for a link behind its answer as well: a
                         put that finds its instance's depth full, and no
                         room for one more in storage lent past what
                         zext_replay_publisher_storage_size says, gives up
                         the oldest frame that such a link alone waits for;
                         under replay-serve-holds-sends on, an event past the
                         last max(1, depth/2) gives up that link's oldest.
                         The put does not wait for that link, whatever the
                         congestion control of the publisher,
                         Z_CONGESTION_CONTROL_BLOCK too, and answers no error
                         for it: the counts tell what was given up */
  uint32_t instances; /* at least 1 */
} zext_replay_shape_t;

/* What a publisher's cache did, written by
 * zext_replay_publisher_get_counts. */
typedef struct zext_replay_publisher_counts_t {
  size_t struct_size; /* sizeof this struct, set by the program */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  uint64_t recorded;
  uint64_t deferred_overwritten; /* events a link was to have behind its answer
                                    and has not, one for each link: too many
                                    were held (depth of the shape says how
                                    many), or the link was lost. The put that
                                    gave one up did not wait for the link,
                                    under Z_CONGESTION_CONTROL_BLOCK either,
                                    and answered no error for it. A frame held
                                    for every link counts for each link it was
                                    to go to as it was put that gets it behind
                                    no answer of its own. This one and the next
                                    may fall again by a frame counted while it
                                    was being sent that then went */
  uint64_t periodic_replaced; /* periodic frames a link was to have so and has
                                 not: replaced by a later one, or so lost */
  uint64_t answers;
  uint64_t answers_short; /* answers
                             over with no final behind the whole of them: ended
                             by an error reply, or their link or the session
                             ended before the final left. Of a query past the
                             32 of a session answered at once, the first
                             alone */
} zext_replay_publisher_counts_t;

/* Under segmented: the segment profile and the program's values of its
 * fields (JSON, BORROWED for the call), the first transfer number and the
 * size of a piece's chunk. Not read under frame-per-sample. Every frame
 * answered after the first, in the same answer or a later one, carries the
 * next number: answers are numbered on, back to first_transfer only past the
 * largest number the field holds. */
typedef struct zext_replay_serve_options_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  const char *segment_profile;
  const char *segment_values;
  size_t chunk_bytes;
  uint64_t first_transfer;
} zext_replay_serve_options_t;

typedef struct zext_owned_replay_publisher_t {
  void *_handle;
} zext_owned_replay_publisher_t;
typedef struct zext_loaned_replay_publisher_t {
  void *_handle;
} zext_loaned_replay_publisher_t;
typedef struct zext_moved_replay_publisher_t {
  zext_owned_replay_publisher_t _this;
} zext_moved_replay_publisher_t;

/* The storage a cache of shape takes, written to out (0 on every error). Z_OK;
 * ZEXT_ERR_NULL for a NULL shape or out; Z_EINVAL for a struct_size short of
 * the base or a shape with no depth, instance or frame room;
 * ZEXT_ERR_UNSUPPORTED for a longer shape with a member this library does not
 * have; ZEXT_ERR_SYSTEM_OUT_OF_MEMORY for a size past what an object may
 * take. */
#if defined(ZEXT_FEATURE_REPLAY_CACHE) && ZEXT_FEATURE_REPLAY_CACHE == 1
ZEXT_API z_result_t ZEXT_CALL
zext_replay_publisher_storage_size(const zext_replay_shape_t *shape,
                                   size_t *out);

/* A cache of shape in the len bytes at storage, which may start at any address
 * and hold anything, and are the program's again once the cache is dropped; on
 * session (whose policies and REPLAY_DEPTH_MAX it reads once), putting the
 * message on publisher. this_ holds the null state on every error; refusal may
 * be NULL. Z_OK; ZEXT_ERR_NULL for a NULL argument; ZEXT_ERR_SESSION_CLOSED;
 * ZEXT_ERR_CONFIG_INVALID_VALUE (-89) for a shape out of range (a depth past
 * the session's REPLAY_DEPTH_MAX among them), refusal saying why; Z_EINVAL for a
 * len short of what zext_replay_publisher_storage_size answers;
 * ZEXT_ERR_SYSTEM_OUT_OF_MEMORY when the heap has no room for the cache.
 * Since revision @abi-revision(replay-publisher-storage-first). */
ZEXT_API z_result_t ZEXT_CALL zext_replay_publisher_new_in(
    zext_owned_replay_publisher_t *this_, void *storage, size_t len,
    const z_loaned_session_t *session, const z_loaned_publisher_t *publisher,
    const zext_replay_shape_t *shape, z_owned_string_t *refusal);

/* Record a frame sent at time_ms on instance, without putting it. Z_OK;
 * Z_EINVAL (-75) for no such instance or a frame past frame_max (nothing
 * recorded); ZEXT_ERR_NULL. */
ZEXT_API z_result_t ZEXT_CALL
zext_replay_publisher_record(const zext_loaned_replay_publisher_t *this_,
                             size_t instance, uint64_t time_ms,
                             const uint8_t *frame, size_t len);

/* Record a frame and put it, to the links that are answered behind their
 * answers; dispatch (may be NULL) says whether one was held for any under
 * replay-serve-holds-sends. Under
 * segmented the frame goes out as the pieces of the serve function's profile,
 * so such a cache puts nothing before it serves. Z_OK when put or held; the
 * put's code when it failed (the frame is recorded), or when one peer took a
 * piece and another missed it, every piece having been put; Z_EINVAL for no such
 * instance, a frame past frame_max, an unknown kind, or a segmented cache that
 * does not serve yet (nothing recorded); ZEXT_ERR_NULL. */
ZEXT_API z_result_t ZEXT_CALL
zext_replay_publisher_put(const zext_loaned_replay_publisher_t *this_,
                          size_t instance, uint64_t time_ms,
                          const uint8_t *frame, size_t len,
                          zext_replay_kind_t kind,
                          zext_replay_dispatch_t *dispatch);

/* No segment profile, chunks of 0 bytes. */
ZEXT_API void ZEXT_CALL
zext_replay_serve_options_default(zext_replay_serve_options_t *this_);

/* Declare the cache's queryable on keyexpr followed by suffix. options may be
 * NULL under frame-per-sample, which judges the ones it is given and uses none.
 * Z_OK; ZEXT_ERR_NULL; Z_EINVAL for a struct_size short of the base, text that is
 * not UTF-8, a cache that serves already, or a chunk of 0 under segmented;
 * ZEXT_ERR_UNSUPPORTED for a reserved byte of options set, or a byte set
 * past this library's struct;
 * Z_EINVAL for a suffixed key that is no key expression;
 * ZEXT_ERR_CONFIG_INVALID_VALUE for a segment profile or values refused;
 * ZEXT_ERR_SYSTEM_OUT_OF_MEMORY when the heap has no room for the key or a
 * profile; otherwise what z_declare_queryable answers. */
ZEXT_API z_result_t ZEXT_CALL zext_replay_publisher_serve(
    const zext_loaned_replay_publisher_t *this_,
    const z_loaned_keyexpr_t *keyexpr, const char *suffix,
    const zext_replay_serve_options_t *options, z_owned_string_t *refusal);

/* Where the cache stands, ZEXT_REPLAY_SERVING_*, written to out; out means
 * something on Z_OK alone, and is 0 on an error. Z_OK; ZEXT_ERR_NULL for a NULL
 * or dropped publisher or a NULL out. */
ZEXT_API z_result_t ZEXT_CALL zext_replay_publisher_get_phase(
    const zext_loaned_replay_publisher_t *this_,
    zext_replay_serving_phase_t *out);
ZEXT_API z_result_t ZEXT_CALL
zext_replay_publisher_get_counts(const zext_loaned_replay_publisher_t *this_,
                                 zext_replay_publisher_counts_t *out);

ZEXT_API const zext_loaned_replay_publisher_t *ZEXT_CALL
zext_replay_publisher_loan(const zext_owned_replay_publisher_t *this_);
ZEXT_API zext_moved_replay_publisher_t *ZEXT_CALL
zext_replay_publisher_move(zext_owned_replay_publisher_t *this_);
/* Undeclares the queryable; the storage is the program's again on return. An
 * answer under way is cut. What links are owed is sent first, for which this
 * waits up to 1 s for the links' room and reads none of them, so no callback but
 * one of a subscriber of the same session can run in it, where the cache is null
 * already; what is left then is counted, in messages_lost_this_life of the link
 * and in the session's messages_lost (zext/links.h). */
ZEXT_API void ZEXT_CALL
zext_replay_publisher_drop(zext_moved_replay_publisher_t *this_);
ZEXT_API void ZEXT_CALL
zext_internal_replay_publisher_null(zext_owned_replay_publisher_t *this_);
ZEXT_API bool ZEXT_CALL zext_internal_replay_publisher_check(
    const zext_owned_replay_publisher_t *this_);
#endif /* ZEXT_FEATURE_REPLAY_CACHE */

/* One sample handed to the program: 56 bytes on a 64-bit target, 36 on a 32-bit
 * one, with no padding. It, the frame and the verdict it points to are valid
 * only for the call; struct_size states the bytes the library filled (THE
 * STRUCTS A CALLBACK IS HANDED, at zext_declaration_event_t in routing.h), and
 * the verdict's own states the verdict's. */
typedef struct zext_replay_sample_t {
  size_t struct_size;
  const uint8_t *frame;
  size_t len;
  const zext_e2e_verdict_t *verdict; /* never NULL; zero but its struct_size
                                        when judged is false */
  z_id_t node;                  /* the node a reply came from, all zero where
                                   it is not known, as for a live sample */
  bool from_replay;             /* a reply; false for a live sample */
  bool judged;                  /* false when stream is none the receiver
                                   has */
  uint8_t reserved[sizeof(size_t) - 2]; /* zero */
} zext_replay_sample_t;

/* The options of a subscriber, read by zext_replay_subscriber_storage_size and
 * zext_replay_subscriber_new_in under SIZED STRUCTS (zext.h); the program takes the defaults from
 * zext_replay_subscriber_options_default and states the rest. */
typedef struct zext_replay_subscriber_options_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  size_t slot_count; /* the publishers told apart at once, at least 1 */
  size_t held_count; /* the live samples held before the first round is over,
                        under hold-back, where 0 is refused; under deliver
                        none is held, and 0 takes no storage */
  size_t held_cell;  /* the longest live sample held */
  size_t depth;     /* the publishers' ring depth, at least 1 */
  size_t max_in_flight; /* 0: no bound of its own; never above
                           QUERIER_MAX_PENDING_QUERIES (0: none) */
  size_t stream;    /* the receiver's stream (0 under sender keying) */
  const zext_loaned_time_base_t *time_base; /* held while the subscriber
                                              lives; NULL: the library's
                                              clock */
  const char *segment_profile; /* under segmented: the pieces' profile (JSON,
                                  BORROWED); not read otherwise */
  uint32_t progress_ms; /* 1 to 2147483647, no default */
  uint32_t round_ms;    /* 1 to 2147483647, no default */
} zext_replay_subscriber_options_t;

/* What a subscriber did with the replies and samples it was handed, written
 * by zext_replay_subscriber_get_counts. */
typedef struct zext_replay_subscriber_counts_t {
  size_t struct_size; /* sizeof this struct, set by the program */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  uint64_t late_replies; /* of an abandoned round's query: neither judged nor
                            handed on, as the live samples have gone on ahead */
  uint64_t unknown_replies;
  uint64_t duplicates;
  uint64_t stale;
  uint64_t held;
  uint64_t table_full;
  uint64_t abandoned; /* rounds: a deadline passed, the store of held samples
                         was full, or a query failed: the sum of the four
                         counts after it */
  uint64_t abandoned_no_progress;  /* no reply came within progress_ms */
  uint64_t abandoned_round_time;   /* the round lasted round_ms, replies coming
                                      all the while. Of two deadlines passed
                                      the one that passed first is counted, and
                                      so the same however late the program
                                      polls */
  uint64_t abandoned_hold_full;    /* a live sample came that held had no room
                                      for */
  uint64_t abandoned_query_failed; /* every query ended, one of them answered
                                      with an error, refused by the session
                                      (which had no room for it, among
                                      others), or ended by its close */
  uint64_t frames_given_up; /* segmented: a piece never came */
  uint64_t unjoined_pieces; /* segmented: not a piece, bad CRC, no place */
  uint64_t declarations_lost; /* declarations of the publishers' queryables
                                 the watch lost (ZEXT_DECLARATION_LOST). The
                                 subscriber then reads what each peer holds from
                                 the start and asks a publisher it missed; until
                                 it has, the rounds may miss a publisher or wait
                                 on one that went. At least how many peers
                                 declared one the session had no room for: those
                                 publishers are missed while their links last */
} zext_replay_subscriber_counts_t;

typedef struct zext_owned_replay_subscriber_t {
  void *_handle;
} zext_owned_replay_subscriber_t;
typedef struct zext_loaned_replay_subscriber_t {
  void *_handle;
} zext_loaned_replay_subscriber_t;
typedef struct zext_moved_replay_subscriber_t {
  zext_owned_replay_subscriber_t _this;
} zext_moved_replay_subscriber_t;

/* No publisher, no sample held, a depth of 1, the querier's bound, stream 0, the library's
 * clock, and no deadlines. */
#if defined(ZEXT_FEATURE_REPLAY_CACHE) && ZEXT_FEATURE_REPLAY_CACHE == 1
ZEXT_API void ZEXT_CALL
zext_replay_subscriber_options_default(zext_replay_subscriber_options_t *this_);

/* The storage a subscriber of options takes, wherever it starts, by
 * slot_count, held_count and held_cell, whatever the session's
 * replay-live-before-answer policy. *out is 0 on every error. Z_OK; Z_EINVAL
 * for a slot_count of 0; ZEXT_ERR_NULL; ZEXT_ERR_SYSTEM_OUT_OF_MEMORY for a
 * size past what an object may take. The storage holds a row and the place of
 * its query for each of slot_count, and the held samples.
 * Since revision @abi-revision(replay-subscriber-places-in-storage). */
ZEXT_API z_result_t ZEXT_CALL zext_replay_subscriber_storage_size(
    const zext_replay_subscriber_options_t *options, size_t *out);

/* A replay subscriber of keyexpr on session, watching for keyexpr followed by
 * suffix, judging by receiver (taken), handing each sample to callback. It
 * lies in the len bytes at storage, which may start at any address and hold
 * anything. The program keeps them as long as the subscriber's closure lives:
 * they are its own again once the closure's drop has run, and not before (see
 * zext_replay_subscriber_drop); a program that frees or gives them again does
 * so in that drop or after it ran. The receiver and the closure are taken on
 * every path, and a refusal drops both, the closure's drop then running as it
 * does for zext_replay_subscriber_drop. Z_OK; ZEXT_ERR_NULL (also for a NULL closure,
 * one of no call, or a dropped time base); ZEXT_ERR_UNSUPPORTED for a time
 * base in a build without the time base's functions; ZEXT_ERR_SESSION_CLOSED;
 * Z_EINVAL (-75) for an option out of range, or a len short of what
 * zext_replay_subscriber_storage_size answers for options;
 * Z_EINVAL for a suffixed key that is no key expression; under
 * replay-reply-shape segmented, ZEXT_ERR_NULL for no segment_profile and
 * ZEXT_ERR_CONFIG_INVALID_VALUE for one refused;
 * ZEXT_ERR_SYSTEM_OUT_OF_MEMORY when the heap has no room for the
 * subscriber, or the session none for the query of a publisher that stands
 * already and is asked before this returns; otherwise what declaring the
 * subscription or the watch answers. Under segmented every payload, live or
 * replied, is joined from its pieces before it is judged; a frame with a
 * piece missing is given up and counted. The replies to each query are
 * joined apart from every other query's, so a publisher may number the
 * transfers of each answer from the same first number or on from its last
 * answer: both are joined alike, and a frame two answers carry is told by
 * its counter, never by its transfer number.
 * Since revision @abi-revision(replay-subscriber-storage-told-its-length). */
ZEXT_API z_result_t ZEXT_CALL zext_replay_subscriber_new_in(
    zext_owned_replay_subscriber_t *this_, void *storage, size_t len,
    const z_loaned_session_t *session, const z_loaned_keyexpr_t *keyexpr,
    const char *suffix,
    zext_moved_e2e_receiver_t *receiver,
    zext_moved_closure_replay_sample_t *callback,
    const zext_replay_subscriber_options_t *options);

/* Judge the deadlines now and hand on what an ended round released, and read
 * what each peer holds again where the watch lost declarations and the session
 * had no listener to spare then (declarations_lost). */
ZEXT_API z_result_t ZEXT_CALL
zext_replay_subscriber_poll(const zext_loaned_replay_subscriber_t *this_);
/* Where the round stands, ZEXT_REPLAY_ROUND_*, written to out; out means
 * something on Z_OK alone, and is 0 on an error. Z_OK; ZEXT_ERR_NULL for a NULL
 * or dropped subscriber or a NULL out. */
ZEXT_API z_result_t ZEXT_CALL zext_replay_subscriber_get_phase(
    const zext_loaned_replay_subscriber_t *this_,
    zext_replay_round_phase_t *out);
ZEXT_API z_result_t ZEXT_CALL
zext_replay_subscriber_get_counts(const zext_loaned_replay_subscriber_t *this_,
                                  zext_replay_subscriber_counts_t *out);

ZEXT_API const zext_loaned_replay_subscriber_t *ZEXT_CALL
zext_replay_subscriber_loan(const zext_owned_replay_subscriber_t *this_);
ZEXT_API zext_moved_replay_subscriber_t *ZEXT_CALL
zext_replay_subscriber_move(zext_owned_replay_subscriber_t *this_);
/* Nothing is handed on after this returns, and the queries still in flight are
 * ended. THE STORAGE MUST STAY ALIVE UNTIL THE CLOSURE'S DROP HAS RUN. This
 * call does not wait for that: the drop may run after this returns, whenever a
 * callback of the library's for this subscriber is still running then, on
 * another thread too, as it also may be where this is called inside a callback.
 * So do not free or reuse the storage because this returned: do it in the
 * closure's drop, or after that ran. Give the closure a drop: without one,
 * nothing tells when the storage is free. */
ZEXT_API void ZEXT_CALL
zext_replay_subscriber_drop(zext_moved_replay_subscriber_t *this_);
ZEXT_API void ZEXT_CALL
zext_internal_replay_subscriber_null(zext_owned_replay_subscriber_t *this_);
ZEXT_API bool ZEXT_CALL zext_internal_replay_subscriber_check(
    const zext_owned_replay_subscriber_t *this_);
#endif /* ZEXT_FEATURE_REPLAY_CACHE */

/* ================================================ pointer types of the functions */

typedef z_result_t (ZEXT_CALL *zext_pfn_replay_publisher_storage_size_t)(
    const zext_replay_shape_t *shape, size_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_replay_publisher_new_in_t)(
    zext_owned_replay_publisher_t *this_, void *storage, size_t len,
    const z_loaned_session_t *session, const z_loaned_publisher_t *publisher,
    const zext_replay_shape_t *shape, z_owned_string_t *refusal);
typedef z_result_t (ZEXT_CALL *zext_pfn_replay_publisher_record_t)(
    const zext_loaned_replay_publisher_t *this_, size_t instance,
    uint64_t time_ms, const uint8_t *frame, size_t len);
typedef z_result_t (ZEXT_CALL *zext_pfn_replay_publisher_put_t)(
    const zext_loaned_replay_publisher_t *this_, size_t instance,
    uint64_t time_ms, const uint8_t *frame, size_t len, zext_replay_kind_t kind,
    zext_replay_dispatch_t *dispatch);
typedef void (ZEXT_CALL *zext_pfn_replay_serve_options_default_t)(
    zext_replay_serve_options_t *this_);
typedef z_result_t (ZEXT_CALL *zext_pfn_replay_publisher_serve_t)(
    const zext_loaned_replay_publisher_t *this_,
    const z_loaned_keyexpr_t *keyexpr, const char *suffix,
    const zext_replay_serve_options_t *options, z_owned_string_t *refusal);
typedef z_result_t (ZEXT_CALL *zext_pfn_replay_publisher_get_phase_t)(
    const zext_loaned_replay_publisher_t *this_,
    zext_replay_serving_phase_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_replay_publisher_get_counts_t)(
    const zext_loaned_replay_publisher_t *this_,
    zext_replay_publisher_counts_t *out);
typedef const zext_loaned_replay_publisher_t *(
    ZEXT_CALL *zext_pfn_replay_publisher_loan_t)(
    const zext_owned_replay_publisher_t *this_);
typedef zext_moved_replay_publisher_t *(
    ZEXT_CALL *zext_pfn_replay_publisher_move_t)(
    zext_owned_replay_publisher_t *this_);
typedef void (ZEXT_CALL *zext_pfn_replay_publisher_drop_t)(
    zext_moved_replay_publisher_t *this_);
typedef void (ZEXT_CALL *zext_pfn_internal_replay_publisher_null_t)(
    zext_owned_replay_publisher_t *this_);
typedef bool (ZEXT_CALL *zext_pfn_internal_replay_publisher_check_t)(
    const zext_owned_replay_publisher_t *this_);
typedef void (ZEXT_CALL *zext_pfn_replay_subscriber_options_default_t)(
    zext_replay_subscriber_options_t *this_);
typedef z_result_t (ZEXT_CALL *zext_pfn_replay_subscriber_storage_size_t)(
    const zext_replay_subscriber_options_t *options, size_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_replay_subscriber_new_in_t)(
    zext_owned_replay_subscriber_t *this_, void *storage, size_t len,
    const z_loaned_session_t *session, const z_loaned_keyexpr_t *keyexpr,
    const char *suffix,
    zext_moved_e2e_receiver_t *receiver,
    zext_moved_closure_replay_sample_t *callback,
    const zext_replay_subscriber_options_t *options);
typedef z_result_t (ZEXT_CALL *zext_pfn_replay_subscriber_poll_t)(
    const zext_loaned_replay_subscriber_t *this_);
typedef z_result_t (ZEXT_CALL *zext_pfn_replay_subscriber_get_phase_t)(
    const zext_loaned_replay_subscriber_t *this_,
    zext_replay_round_phase_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_replay_subscriber_get_counts_t)(
    const zext_loaned_replay_subscriber_t *this_,
    zext_replay_subscriber_counts_t *out);
typedef const zext_loaned_replay_subscriber_t *(
    ZEXT_CALL *zext_pfn_replay_subscriber_loan_t)(
    const zext_owned_replay_subscriber_t *this_);
typedef zext_moved_replay_subscriber_t *(
    ZEXT_CALL *zext_pfn_replay_subscriber_move_t)(
    zext_owned_replay_subscriber_t *this_);
typedef void (ZEXT_CALL *zext_pfn_replay_subscriber_drop_t)(
    zext_moved_replay_subscriber_t *this_);
typedef void (ZEXT_CALL *zext_pfn_internal_replay_subscriber_null_t)(
    zext_owned_replay_subscriber_t *this_);
typedef bool (ZEXT_CALL *zext_pfn_internal_replay_subscriber_check_t)(
    const zext_owned_replay_subscriber_t *this_);

#ifdef __cplusplus
}
#endif

#endif /* INCLUDE_ZEXT_REPLAY_H */
