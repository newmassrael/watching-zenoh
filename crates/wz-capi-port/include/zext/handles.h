/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * zext/handles.h -- the forms every handle and callback shares: how the
 * library calls a program's callbacks, the closures it calls again and
 * again, the time base's types, and the generic zext_loan / zext_loan_mut /
 * zext_move / zext_drop.
 *
 * Part of zext.h, whose opening comment states the rules every declaration
 * here follows; a program includes zext.h after zenoh-pico.h.
 */

#ifndef INCLUDE_ZEXT_HANDLES_H
#define INCLUDE_ZEXT_HANDLES_H

#include "api.h"
#include "errors.h"

#ifdef __cplusplus
extern "C" {
#endif

/* ================================================ callbacks
 *
 * This section states how the library calls a program's
 * subscriber and queryable callbacks. A callback is called as zenoh-pico calls it: with no lock of
 * the library held, on the thread that delivers: one that reads the session,
 * or one whose put reached the callback.
 * @arm(multi-threaded)
 * The read task is one that reads the session.
 * @arm-end
 * @arm(single-threaded)
 * A thread that calls zp_read is one that reads the session.
 * @arm-end
 * So a callback may run on two threads at once and may be called again from
 * inside itself:
 *
 *   a put        made inside a subscriber's callback that reaches that same
 *                subscriber calls the callback again from inside itself,
 *                before the put returns, at any depth, as zenoh-pico's
 *                recursion does; every other subscriber it reaches is
 *                handed it inside the put as well.
 *   a get        of the session's own made inside a queryable's callback that
 *                reaches that same queryable calls the callback again from
 *                inside itself, before the get returns, as zenoh-pico's
 *                _z_trigger_queryables does; there is no depth limit, so a
 *                callback that asks itself every time recurses until its
 *                stack runs out, in zenoh-pico as here.
 *   a liveliness subscriber declared with history is handed the tokens the
 *                session already knows inside the declaration, on the
 *                declaring thread, one at a time with no lock held, before
 *                its peers are asked for the rest, as zenoh-pico's is.
 *
 * A QUERY WAITS, AND WHAT FOLLOWS IT WAITS BEHIND IT. What a link brings is
 * handed in the order its peer sent it. A query is not handed at two times, and
 * what its link brings behind it waits with it, a put or a delete to a
 * subscriber, a token to a liveliness subscriber, a reply to its get and the
 * get's end among them, all handed in that order once the wait is over:
 *   - just after the link came up, until the session has told the node there
 *     of all it has declared;
 *   - while the link has no room yet for a reply, or for the end of a query's
 *     replies, that the session has to send on it, for as long as a message that
 *     may not be dropped waits for the node there (block/wait_before_close,
 *     zext/config.h).
 * What waits is kept in one fixed place of the session's. Once that is full the
 * oldest of what waits that is no query is handed before the queries it came
 * behind, as many as make room, so that two sessions that fill each other's
 * links both go on. Queries keep their order among themselves then, and
 * everything else keeps its own, so a reply never comes before a put its peer
 * sent before it; the program's log says when it first happens, and at each
 * doubling of the count. Only then may a program that answers from what its
 * subscriber was handed answer with a value the asking node wrote after it
 * asked. A node whose next write must never reach the answer writes once every
 * reply of its get has come. The queries of a group do not wait so.
 * A node that took nothing for the whole of that wait is waited for no longer.
 * Under a tx-expiry-keeps-session policy that is off, its link is closed. Under
 * one that is on, which it is unless stated, the queries that wait are handed in
 * their order with the link as full as before, and until that node takes
 * something their answers wait for nothing: a reply the session has no place
 * left to keep is refused, z_query_reply answers ZEXT_ERR_TRANSPORT_TX_FAILED
 * (-100), and the get it was for ends with an error and then its end. Each get
 * is ended once. The end of one get may then come after a reply to a later one:
 * the order the ends of two gets come in is promised by neither this library nor
 * zenoh-pico, which finds the get an end is for by its number.
 *
 * The library lets go of a callback once, after its last call has returned:
 * then its drop runs, and z_undeclare_subscriber returns after it, as
 * zenoh-pico's undeclare does.
 *
 * z_cancellation_token_cancel ends the gets its token was handed to
 * (z_get, z_querier_get, z_liveliness_get), which hand out nothing more. Called
 * from outside every callback it returns once each of those gets has let go of
 * its callback, so it waits for one that runs on another thread. Called from
 * inside a callback of the library, whichever get's, subscriber's or
 * session's, or inside a get's drop, it waits for none and answers 0 at once,
 * so a get may be cancelled from inside its own callback, and two callbacks may
 * cancel each other's gets, on one thread or on two: a get whose callback runs
 * lets go of it once, after that call has returned.
 *
 * A library built without std has no thread-local storage to mark a thread
 * inside a callback with.
 * @arm(multi-threaded)
 * It marks each by a link in that thread's own frame, which has no room to
 * fill, so every callback runs.
 * @arm-end
 * @arm(single-threaded)
 * The program calls from one thread at a time, so it marks them by one count,
 * which has no room to fill, and every callback runs.
 * @arm-end
 */

/* How many callbacks the library did not run: 0 in every build, as none
 * refuses a callback. */
#if defined(ZEXT_FEATURE_CALLBACKS_REFUSED) && ZEXT_FEATURE_CALLBACKS_REFUSED == 1
ZEXT_API size_t ZEXT_CALL zext_callbacks_get_refused(void);
#endif

typedef size_t (ZEXT_CALL *zext_pfn_callbacks_get_refused_t)(void);

/* ================================================ closures
 *
 * A callback the library calls again and again is a closure: the call, the
 * program's context, and a drop that runs once, with the context, when the
 * library lets the closure go. zext_closure_<event>(&c, call, drop, context)
 * builds one; the function that takes it takes zext_closure_<event>_move(&c),
 * after which the library owns it. A closure the program keeps is ended with
 * zext_closure_<event>_drop, which runs its drop at most once. call is
 * required for the closure to be called; drop and context may be NULL.
 *
 * The call takes the event first and the context last, as zenoh-pico's
 * closures do (z_closure_sample), and the closure has the owned, loaned and
 * moved forms zenoh-pico's closures have (z_owned_closure_sample_t,
 * z_loaned_closure_sample_t, z_moved_closure_sample_t). The event is lent
 * for the call only: a program that keeps any of it copies it.
 *
 * zext_closure_<event> answers Z_OK, or ZEXT_ERR_NULL for a NULL closure;
 * it does not call drop on failure. Every closure type is declared in every
 * build; its functions are present in a build with the capability of the
 * function that takes it. The event types are declared by the header of that
 * function. */

struct zext_declaration_event_t;
struct zext_loaned_link_event_with_cause_t;
struct zext_supervision_expiry_t;
struct zext_stream_loss_t;
struct zext_replay_sample_t;
struct zext_transfer_event_t;

/* declaration_event: what a peer declared or retracted, told to a
 * declaration listener. */
typedef void (ZEXT_CALL *zext_closure_declaration_event_callback_t)(
    const struct zext_declaration_event_t *event, void *context);
typedef struct zext_loaned_closure_declaration_event_t {
  void *context;
  zext_closure_declaration_event_callback_t call;
  z_closure_drop_callback_t drop;
} zext_loaned_closure_declaration_event_t;
typedef struct zext_owned_closure_declaration_event_t {
  zext_loaned_closure_declaration_event_t _val;
} zext_owned_closure_declaration_event_t;
typedef struct zext_moved_closure_declaration_event_t {
  zext_owned_closure_declaration_event_t _this;
} zext_moved_closure_declaration_event_t;

/* link_event_with_cause: a link that came or left, with why it left, lent to
 * a link events listener. */
typedef void (ZEXT_CALL *zext_closure_link_event_with_cause_callback_t)(
    const struct zext_loaned_link_event_with_cause_t *event, void *context);
typedef struct zext_loaned_closure_link_event_with_cause_t {
  void *context;
  zext_closure_link_event_with_cause_callback_t call;
  z_closure_drop_callback_t drop;
} zext_loaned_closure_link_event_with_cause_t;
typedef struct zext_owned_closure_link_event_with_cause_t {
  zext_loaned_closure_link_event_with_cause_t _val;
} zext_owned_closure_link_event_with_cause_t;
typedef struct zext_moved_closure_link_event_with_cause_t {
  zext_owned_closure_link_event_with_cause_t _this;
} zext_moved_closure_link_event_with_cause_t;

/* supervision: a checkpoint of the node's supervisor that missed its
 * deadline. */
typedef void (ZEXT_CALL *zext_closure_supervision_callback_t)(
    const struct zext_supervision_expiry_t *event, void *context);
typedef struct zext_loaned_closure_supervision_t {
  void *context;
  zext_closure_supervision_callback_t call;
  z_closure_drop_callback_t drop;
} zext_loaned_closure_supervision_t;
typedef struct zext_owned_closure_supervision_t {
  zext_loaned_closure_supervision_t _val;
} zext_owned_closure_supervision_t;
typedef struct zext_moved_closure_supervision_t {
  zext_owned_closure_supervision_t _this;
} zext_moved_closure_supervision_t;

/* stream_loss: a periodic stream a stream supervisor judged lost. */
typedef void (ZEXT_CALL *zext_closure_stream_loss_callback_t)(
    const struct zext_stream_loss_t *event, void *context);
typedef struct zext_loaned_closure_stream_loss_t {
  void *context;
  zext_closure_stream_loss_callback_t call;
  z_closure_drop_callback_t drop;
} zext_loaned_closure_stream_loss_t;
typedef struct zext_owned_closure_stream_loss_t {
  zext_loaned_closure_stream_loss_t _val;
} zext_owned_closure_stream_loss_t;
typedef struct zext_moved_closure_stream_loss_t {
  zext_owned_closure_stream_loss_t _this;
} zext_moved_closure_stream_loss_t;

/* replay_sample: a sample, live or replayed, handed by a replay subscriber. */
typedef void (ZEXT_CALL *zext_closure_replay_sample_callback_t)(
    const struct zext_replay_sample_t *event, void *context);
typedef struct zext_loaned_closure_replay_sample_t {
  void *context;
  zext_closure_replay_sample_callback_t call;
  z_closure_drop_callback_t drop;
} zext_loaned_closure_replay_sample_t;
typedef struct zext_owned_closure_replay_sample_t {
  zext_loaned_closure_replay_sample_t _val;
} zext_owned_closure_replay_sample_t;
typedef struct zext_moved_closure_replay_sample_t {
  zext_owned_closure_replay_sample_t _this;
} zext_moved_closure_replay_sample_t;

/* transfer: a transfer a transfer receiver completed or let go. */
typedef void (ZEXT_CALL *zext_closure_transfer_callback_t)(
    const struct zext_transfer_event_t *event, void *context);
typedef struct zext_loaned_closure_transfer_t {
  void *context;
  zext_closure_transfer_callback_t call;
  z_closure_drop_callback_t drop;
} zext_loaned_closure_transfer_t;
typedef struct zext_owned_closure_transfer_t {
  zext_loaned_closure_transfer_t _val;
} zext_owned_closure_transfer_t;
typedef struct zext_moved_closure_transfer_t {
  zext_owned_closure_transfer_t _this;
} zext_moved_closure_transfer_t;

/* remote-declaration-watch or declarations-synced-event */
#if (defined(ZEXT_FEATURE_REMOTE_DECLARATION_WATCH) && \
     ZEXT_FEATURE_REMOTE_DECLARATION_WATCH == 1) || \
    (defined(ZEXT_FEATURE_DECLARATIONS_SYNCED_EVENT) && \
     ZEXT_FEATURE_DECLARATIONS_SYNCED_EVENT == 1)
ZEXT_API z_result_t ZEXT_CALL
zext_closure_declaration_event(zext_owned_closure_declaration_event_t *closure,
                               zext_closure_declaration_event_callback_t call,
                               z_closure_drop_callback_t drop, void *context);
ZEXT_API void ZEXT_CALL zext_closure_declaration_event_call(
    const zext_loaned_closure_declaration_event_t *closure,
    const struct zext_declaration_event_t *event);
ZEXT_API const zext_loaned_closure_declaration_event_t *ZEXT_CALL
zext_closure_declaration_event_loan(
    const zext_owned_closure_declaration_event_t *closure);
ZEXT_API zext_moved_closure_declaration_event_t *ZEXT_CALL
zext_closure_declaration_event_move(
    zext_owned_closure_declaration_event_t *closure);
ZEXT_API void ZEXT_CALL zext_closure_declaration_event_drop(
    zext_moved_closure_declaration_event_t *closure);
ZEXT_API void ZEXT_CALL zext_internal_closure_declaration_event_null(
    zext_owned_closure_declaration_event_t *closure);
ZEXT_API bool ZEXT_CALL zext_internal_closure_declaration_event_check(
    const zext_owned_closure_declaration_event_t *closure);
#endif

/* link-event-cause */
#if defined(Z_FEATURE_CONNECTIVITY) && Z_FEATURE_CONNECTIVITY == 1 && \
    defined(ZEXT_FEATURE_LINK_EVENT_CAUSE) && ZEXT_FEATURE_LINK_EVENT_CAUSE == 1
ZEXT_API z_result_t ZEXT_CALL zext_closure_link_event_with_cause(
    zext_owned_closure_link_event_with_cause_t *closure,
    zext_closure_link_event_with_cause_callback_t call,
    z_closure_drop_callback_t drop, void *context);
ZEXT_API void ZEXT_CALL zext_closure_link_event_with_cause_call(
    const zext_loaned_closure_link_event_with_cause_t *closure,
    const struct zext_loaned_link_event_with_cause_t *event);
ZEXT_API const zext_loaned_closure_link_event_with_cause_t *ZEXT_CALL
zext_closure_link_event_with_cause_loan(
    const zext_owned_closure_link_event_with_cause_t *closure);
ZEXT_API zext_moved_closure_link_event_with_cause_t *ZEXT_CALL
zext_closure_link_event_with_cause_move(
    zext_owned_closure_link_event_with_cause_t *closure);
ZEXT_API void ZEXT_CALL zext_closure_link_event_with_cause_drop(
    zext_moved_closure_link_event_with_cause_t *closure);
ZEXT_API void ZEXT_CALL zext_internal_closure_link_event_with_cause_null(
    zext_owned_closure_link_event_with_cause_t *closure);
ZEXT_API bool ZEXT_CALL zext_internal_closure_link_event_with_cause_check(
    const zext_owned_closure_link_event_with_cause_t *closure);
#endif

/* supervision */
#if defined(ZEXT_FEATURE_SUPERVISION) && ZEXT_FEATURE_SUPERVISION == 1
ZEXT_API z_result_t ZEXT_CALL
zext_closure_supervision(zext_owned_closure_supervision_t *closure,
                         zext_closure_supervision_callback_t call,
                         z_closure_drop_callback_t drop, void *context);
ZEXT_API void ZEXT_CALL
zext_closure_supervision_call(const zext_loaned_closure_supervision_t *closure,
                              const struct zext_supervision_expiry_t *event);
ZEXT_API const zext_loaned_closure_supervision_t *ZEXT_CALL
zext_closure_supervision_loan(const zext_owned_closure_supervision_t *closure);
ZEXT_API zext_moved_closure_supervision_t *ZEXT_CALL
zext_closure_supervision_move(zext_owned_closure_supervision_t *closure);
ZEXT_API void ZEXT_CALL
zext_closure_supervision_drop(zext_moved_closure_supervision_t *closure);
ZEXT_API void ZEXT_CALL zext_internal_closure_supervision_null(
    zext_owned_closure_supervision_t *closure);
ZEXT_API bool ZEXT_CALL zext_internal_closure_supervision_check(
    const zext_owned_closure_supervision_t *closure);
#endif

/* e2e-supervision */
#if defined(ZEXT_FEATURE_E2E_SUPERVISION) && ZEXT_FEATURE_E2E_SUPERVISION == 1
ZEXT_API z_result_t ZEXT_CALL
zext_closure_stream_loss(zext_owned_closure_stream_loss_t *closure,
                         zext_closure_stream_loss_callback_t call,
                         z_closure_drop_callback_t drop, void *context);
ZEXT_API void ZEXT_CALL
zext_closure_stream_loss_call(const zext_loaned_closure_stream_loss_t *closure,
                              const struct zext_stream_loss_t *event);
ZEXT_API const zext_loaned_closure_stream_loss_t *ZEXT_CALL
zext_closure_stream_loss_loan(const zext_owned_closure_stream_loss_t *closure);
ZEXT_API zext_moved_closure_stream_loss_t *ZEXT_CALL
zext_closure_stream_loss_move(zext_owned_closure_stream_loss_t *closure);
ZEXT_API void ZEXT_CALL
zext_closure_stream_loss_drop(zext_moved_closure_stream_loss_t *closure);
ZEXT_API void ZEXT_CALL zext_internal_closure_stream_loss_null(
    zext_owned_closure_stream_loss_t *closure);
ZEXT_API bool ZEXT_CALL zext_internal_closure_stream_loss_check(
    const zext_owned_closure_stream_loss_t *closure);
#endif

/* replay-cache */
#if defined(ZEXT_FEATURE_REPLAY_CACHE) && ZEXT_FEATURE_REPLAY_CACHE == 1
ZEXT_API z_result_t ZEXT_CALL
zext_closure_replay_sample(zext_owned_closure_replay_sample_t *closure,
                           zext_closure_replay_sample_callback_t call,
                           z_closure_drop_callback_t drop, void *context);
ZEXT_API void ZEXT_CALL zext_closure_replay_sample_call(
    const zext_loaned_closure_replay_sample_t *closure,
    const struct zext_replay_sample_t *event);
ZEXT_API const zext_loaned_closure_replay_sample_t *ZEXT_CALL
zext_closure_replay_sample_loan(
    const zext_owned_closure_replay_sample_t *closure);
ZEXT_API zext_moved_closure_replay_sample_t *ZEXT_CALL
zext_closure_replay_sample_move(zext_owned_closure_replay_sample_t *closure);
ZEXT_API void ZEXT_CALL
zext_closure_replay_sample_drop(zext_moved_closure_replay_sample_t *closure);
ZEXT_API void ZEXT_CALL zext_internal_closure_replay_sample_null(
    zext_owned_closure_replay_sample_t *closure);
ZEXT_API bool ZEXT_CALL zext_internal_closure_replay_sample_check(
    const zext_owned_closure_replay_sample_t *closure);
#endif

/* transfer-receiver */
#if defined(ZEXT_FEATURE_TRANSFER_RECEIVER) && ZEXT_FEATURE_TRANSFER_RECEIVER == 1
ZEXT_API z_result_t ZEXT_CALL
zext_closure_transfer(zext_owned_closure_transfer_t *closure,
                      zext_closure_transfer_callback_t call,
                      z_closure_drop_callback_t drop, void *context);
ZEXT_API void ZEXT_CALL
zext_closure_transfer_call(const zext_loaned_closure_transfer_t *closure,
                           const struct zext_transfer_event_t *event);
ZEXT_API const zext_loaned_closure_transfer_t *ZEXT_CALL
zext_closure_transfer_loan(const zext_owned_closure_transfer_t *closure);
ZEXT_API zext_moved_closure_transfer_t *ZEXT_CALL
zext_closure_transfer_move(zext_owned_closure_transfer_t *closure);
ZEXT_API void ZEXT_CALL
zext_closure_transfer_drop(zext_moved_closure_transfer_t *closure);
ZEXT_API void ZEXT_CALL zext_internal_closure_transfer_null(
    zext_owned_closure_transfer_t *closure);
ZEXT_API bool ZEXT_CALL zext_internal_closure_transfer_check(
    const zext_owned_closure_transfer_t *closure);
#endif

typedef z_result_t (ZEXT_CALL *zext_pfn_closure_declaration_event_t)(
    zext_owned_closure_declaration_event_t *closure,
    zext_closure_declaration_event_callback_t call,
    z_closure_drop_callback_t drop,
    void *context);
typedef void (ZEXT_CALL *zext_pfn_closure_declaration_event_call_t)(
    const zext_loaned_closure_declaration_event_t *closure,
    const struct zext_declaration_event_t *event);
typedef const zext_loaned_closure_declaration_event_t *(ZEXT_CALL *zext_pfn_closure_declaration_event_loan_t)(
    const zext_owned_closure_declaration_event_t *closure);
typedef zext_moved_closure_declaration_event_t *(ZEXT_CALL *zext_pfn_closure_declaration_event_move_t)(
    zext_owned_closure_declaration_event_t *closure);
typedef void (ZEXT_CALL *zext_pfn_closure_declaration_event_drop_t)(
    zext_moved_closure_declaration_event_t *closure);
typedef void (ZEXT_CALL *zext_pfn_internal_closure_declaration_event_null_t)(
    zext_owned_closure_declaration_event_t *closure);
typedef bool (ZEXT_CALL *zext_pfn_internal_closure_declaration_event_check_t)(
    const zext_owned_closure_declaration_event_t *closure);
typedef z_result_t (ZEXT_CALL *zext_pfn_closure_link_event_with_cause_t)(
    zext_owned_closure_link_event_with_cause_t *closure,
    zext_closure_link_event_with_cause_callback_t call,
    z_closure_drop_callback_t drop,
    void *context);
typedef void (ZEXT_CALL *zext_pfn_closure_link_event_with_cause_call_t)(
    const zext_loaned_closure_link_event_with_cause_t *closure,
    const struct zext_loaned_link_event_with_cause_t *event);
typedef const zext_loaned_closure_link_event_with_cause_t *(ZEXT_CALL *zext_pfn_closure_link_event_with_cause_loan_t)(
    const zext_owned_closure_link_event_with_cause_t *closure);
typedef zext_moved_closure_link_event_with_cause_t *(ZEXT_CALL *zext_pfn_closure_link_event_with_cause_move_t)(
    zext_owned_closure_link_event_with_cause_t *closure);
typedef void (ZEXT_CALL *zext_pfn_closure_link_event_with_cause_drop_t)(
    zext_moved_closure_link_event_with_cause_t *closure);
typedef void (ZEXT_CALL *zext_pfn_internal_closure_link_event_with_cause_null_t)(
    zext_owned_closure_link_event_with_cause_t *closure);
typedef bool (ZEXT_CALL *zext_pfn_internal_closure_link_event_with_cause_check_t)(
    const zext_owned_closure_link_event_with_cause_t *closure);
typedef z_result_t (ZEXT_CALL *zext_pfn_closure_supervision_t)(
    zext_owned_closure_supervision_t *closure,
    zext_closure_supervision_callback_t call,
    z_closure_drop_callback_t drop,
    void *context);
typedef void (ZEXT_CALL *zext_pfn_closure_supervision_call_t)(
    const zext_loaned_closure_supervision_t *closure,
    const struct zext_supervision_expiry_t *event);
typedef const zext_loaned_closure_supervision_t *(ZEXT_CALL *zext_pfn_closure_supervision_loan_t)(
    const zext_owned_closure_supervision_t *closure);
typedef zext_moved_closure_supervision_t *(ZEXT_CALL *zext_pfn_closure_supervision_move_t)(
    zext_owned_closure_supervision_t *closure);
typedef void (ZEXT_CALL *zext_pfn_closure_supervision_drop_t)(
    zext_moved_closure_supervision_t *closure);
typedef void (ZEXT_CALL *zext_pfn_internal_closure_supervision_null_t)(
    zext_owned_closure_supervision_t *closure);
typedef bool (ZEXT_CALL *zext_pfn_internal_closure_supervision_check_t)(
    const zext_owned_closure_supervision_t *closure);
typedef z_result_t (ZEXT_CALL *zext_pfn_closure_stream_loss_t)(
    zext_owned_closure_stream_loss_t *closure,
    zext_closure_stream_loss_callback_t call,
    z_closure_drop_callback_t drop,
    void *context);
typedef void (ZEXT_CALL *zext_pfn_closure_stream_loss_call_t)(
    const zext_loaned_closure_stream_loss_t *closure,
    const struct zext_stream_loss_t *event);
typedef const zext_loaned_closure_stream_loss_t *(ZEXT_CALL *zext_pfn_closure_stream_loss_loan_t)(
    const zext_owned_closure_stream_loss_t *closure);
typedef zext_moved_closure_stream_loss_t *(ZEXT_CALL *zext_pfn_closure_stream_loss_move_t)(
    zext_owned_closure_stream_loss_t *closure);
typedef void (ZEXT_CALL *zext_pfn_closure_stream_loss_drop_t)(
    zext_moved_closure_stream_loss_t *closure);
typedef void (ZEXT_CALL *zext_pfn_internal_closure_stream_loss_null_t)(
    zext_owned_closure_stream_loss_t *closure);
typedef bool (ZEXT_CALL *zext_pfn_internal_closure_stream_loss_check_t)(
    const zext_owned_closure_stream_loss_t *closure);
typedef z_result_t (ZEXT_CALL *zext_pfn_closure_replay_sample_t)(
    zext_owned_closure_replay_sample_t *closure,
    zext_closure_replay_sample_callback_t call,
    z_closure_drop_callback_t drop,
    void *context);
typedef void (ZEXT_CALL *zext_pfn_closure_replay_sample_call_t)(
    const zext_loaned_closure_replay_sample_t *closure,
    const struct zext_replay_sample_t *event);
typedef const zext_loaned_closure_replay_sample_t *(ZEXT_CALL *zext_pfn_closure_replay_sample_loan_t)(
    const zext_owned_closure_replay_sample_t *closure);
typedef zext_moved_closure_replay_sample_t *(ZEXT_CALL *zext_pfn_closure_replay_sample_move_t)(
    zext_owned_closure_replay_sample_t *closure);
typedef void (ZEXT_CALL *zext_pfn_closure_replay_sample_drop_t)(
    zext_moved_closure_replay_sample_t *closure);
typedef void (ZEXT_CALL *zext_pfn_internal_closure_replay_sample_null_t)(
    zext_owned_closure_replay_sample_t *closure);
typedef bool (ZEXT_CALL *zext_pfn_internal_closure_replay_sample_check_t)(
    const zext_owned_closure_replay_sample_t *closure);
typedef z_result_t (ZEXT_CALL *zext_pfn_closure_transfer_t)(
    zext_owned_closure_transfer_t *closure,
    zext_closure_transfer_callback_t call,
    z_closure_drop_callback_t drop,
    void *context);
typedef void (ZEXT_CALL *zext_pfn_closure_transfer_call_t)(
    const zext_loaned_closure_transfer_t *closure,
    const struct zext_transfer_event_t *event);
typedef const zext_loaned_closure_transfer_t *(ZEXT_CALL *zext_pfn_closure_transfer_loan_t)(
    const zext_owned_closure_transfer_t *closure);
typedef zext_moved_closure_transfer_t *(ZEXT_CALL *zext_pfn_closure_transfer_move_t)(
    zext_owned_closure_transfer_t *closure);
typedef void (ZEXT_CALL *zext_pfn_closure_transfer_drop_t)(
    zext_moved_closure_transfer_t *closure);
typedef void (ZEXT_CALL *zext_pfn_internal_closure_transfer_null_t)(
    zext_owned_closure_transfer_t *closure);
typedef bool (ZEXT_CALL *zext_pfn_internal_closure_transfer_check_t)(
    const zext_owned_closure_transfer_t *closure);

/* ================================================ the time base
 *
 * The one source of monotonic time the library reads (zext/node.h holds its
 * functions). A reading the library keeps in 32-bit milliseconds is derived
 * from it by the library; the program supplies nanoseconds only.
 *
 * The calls the program supplies. now_ns is required; drop may be NULL.
 * struct_size is sizeof(zext_time_base_t) as the program's header declares
 * it (THE SIZE OF A TABLE, at zext_transport_new). A vtable: its context
 * comes first, as the receiver. */
typedef struct zext_time_base_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  void *context;
  uint64_t (ZEXT_CALL *now_ns)(void *context);
  void (ZEXT_CALL *drop)(void *context);
} zext_time_base_t;

/* Where a time base lies: storage of the program's, which it gives
 * zext_time_base_new (zext/node.h). It is all zero when first given (a
 * static, or ZEXT_TIME_BASE_STORAGE_INIT), and the program never frees it nor
 * uses it for anything else while it runs: a session may read the time base
 * after its last reference went. Once the time base's drop(context) ran, the
 * program may give the storage to zext_time_base_new again. Its bytes are
 * the library's to write. The same size on every target. */
#define ZEXT_TIME_BASE_STORAGE_SIZE 120
typedef struct zext_time_base_storage_t {
  uint64_t _opaque[ZEXT_TIME_BASE_STORAGE_SIZE / 8];
} zext_time_base_storage_t;
#define ZEXT_TIME_BASE_STORAGE_INIT {{0}}

/* The handle of a time base the library holds, made by zext_time_base_new
 * (zext/node.h) from a zext_time_base_t: owned by the program until its
 * drop, lent to the functions that read its time. */
typedef struct zext_owned_time_base_t {
  void *_handle;
} zext_owned_time_base_t;
typedef struct zext_loaned_time_base_t {
  void *_handle;
} zext_loaned_time_base_t;
typedef struct zext_moved_time_base_t {
  zext_owned_time_base_t _this;
} zext_moved_time_base_t;

/* ================================================ the entropy source
 *
 * The one source of the random bytes a session draws (zext/node.h holds its
 * functions), when the program supplies one.
 *
 * The calls the program supplies. fill is required; drop may be NULL.
 * struct_size is sizeof(zext_entropy_t) as the program's header declares it
 * (THE SIZE OF A TABLE, at zext_transport_new). A vtable: its context comes
 * first, as the receiver. */
typedef struct zext_entropy_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  void *context;
  z_result_t (ZEXT_CALL *fill)(void *context, uint8_t *buf, size_t len);
  void (ZEXT_CALL *drop)(void *context);
} zext_entropy_t;

/* Where an entropy source lies: storage of the program's, which it gives
 * zext_entropy_new (zext/node.h) and keeps where it is, using it for nothing
 * else, until the source's drop(context) ran; from that call on it is the
 * program's again. Its bytes are the library's to write until then. The same
 * size on every target. */
#define ZEXT_ENTROPY_STORAGE_SIZE 32
typedef struct zext_entropy_storage_t {
  uint64_t _opaque[ZEXT_ENTROPY_STORAGE_SIZE / 8];
} zext_entropy_storage_t;

/* The handle of an entropy source the library holds, made by
 * zext_entropy_new (zext/node.h) from a zext_entropy_t: owned by the program
 * until its drop, lent to the functions that draw from it. */
typedef struct zext_owned_entropy_t {
  void *_handle;
} zext_owned_entropy_t;
typedef struct zext_loaned_entropy_t {
  void *_handle;
} zext_loaned_entropy_t;
typedef struct zext_moved_entropy_t {
  zext_owned_entropy_t _this;
} zext_moved_entropy_t;

#ifdef __cplusplus
}
#endif

/* ================================================ generic handle macros
 *
 * zext_loan(x) lends an owned handle x, zext_move(x) moves it, and
 * zext_drop(m) ends the moved handle m, choosing the function by the handle's
 * type, as zenoh-pico's z_loan / z_move / z_drop do: with C11 _Generic in C,
 * and with overloads in C++.
 * zext_loan_mut(x) lends the mutable form of an owned handle x, which the
 * functions that change a handle take: the segment sender, the e2e
 * sender, the stream supervisor, the instance keyer and the message payload
 * lend one; a program
 * that passes it any other handle does not compile. A C99 program has no
 * _Generic and calls the handle's own functions.
 *
 * Every handle is named here in every build, as its type is declared in
 * every build, so a program that uses these macros compiles whatever the
 * library's capabilities. The lists name a handle's forwarders,
 * zext_internal_generic_<handle>_loan / _loan_mut / _move / _drop: in a
 * build with the handle's capability each calls the handle's function; in a
 * build without it no function makes such a handle, so a program holds none to
 * give back, and the forwarder does what the function does to a handle that
 * holds nothing: loan, loan_mut and move are the cast the functions make, and
 * drop does nothing.
 *
 * This header is read before the domain headers, so a handle is named by its
 * struct tags and its functions are declared again by tag, under the
 * capability their domain header declares them under; a declaration that
 * disagrees with its domain header's does not compile. A handle added to a
 * domain header is added here in four places: its tags and functions, its
 * forwarders, the C11 lists and the C++ overloads. */

#if defined(__cplusplus) || \
    (defined(__STDC_VERSION__) && __STDC_VERSION__ >= 201112L)

#ifdef __cplusplus
extern "C" {
#endif

/* The handles' tags. */
struct zext_owned_transport_t;
struct zext_loaned_transport_t;
struct zext_moved_transport_t;
struct zext_owned_segment_sender_t;
struct zext_loaned_segment_sender_t;
struct zext_moved_segment_sender_t;
struct zext_owned_declaration_listener_t;
struct zext_loaned_declaration_listener_t;
struct zext_moved_declaration_listener_t;
struct zext_owned_link_event_with_cause_t;
struct zext_loaned_link_event_with_cause_t;
struct zext_moved_link_event_with_cause_t;
struct zext_owned_channel_sample_t;
struct zext_loaned_channel_sample_t;
struct zext_moved_channel_sample_t;
struct zext_owned_channel_query_t;
struct zext_loaned_channel_query_t;
struct zext_moved_channel_query_t;
struct zext_owned_channel_reply_t;
struct zext_loaned_channel_reply_t;
struct zext_moved_channel_reply_t;
struct zext_owned_e2e_sender_t;
struct zext_loaned_e2e_sender_t;
struct zext_moved_e2e_sender_t;
struct zext_owned_e2e_receiver_t;
struct zext_loaned_e2e_receiver_t;
struct zext_moved_e2e_receiver_t;
struct zext_owned_stream_supervisor_t;
struct zext_loaned_stream_supervisor_t;
struct zext_moved_stream_supervisor_t;
struct zext_owned_replay_publisher_t;
struct zext_loaned_replay_publisher_t;
struct zext_moved_replay_publisher_t;
struct zext_owned_replay_subscriber_t;
struct zext_loaned_replay_subscriber_t;
struct zext_moved_replay_subscriber_t;
struct zext_owned_message_catalog_t;
struct zext_loaned_message_catalog_t;
struct zext_moved_message_catalog_t;
struct zext_owned_instance_keyer_t;
struct zext_loaned_instance_keyer_t;
struct zext_moved_instance_keyer_t;
struct zext_owned_payload_schema_t;
struct zext_loaned_payload_schema_t;
struct zext_moved_payload_schema_t;
struct zext_owned_message_payload_t;
struct zext_loaned_message_payload_t;
struct zext_moved_message_payload_t;
struct zext_owned_transfer_receiver_t;
struct zext_loaned_transfer_receiver_t;
struct zext_moved_transfer_receiver_t;
struct zext_owned_transfer_sender_t;
struct zext_loaned_transfer_sender_t;
struct zext_moved_transfer_sender_t;
struct zext_owned_transfer_endpoint_t;
struct zext_loaned_transfer_endpoint_t;
struct zext_moved_transfer_endpoint_t;

/* app-transport */
#if defined(ZEXT_FEATURE_APP_TRANSPORT) && ZEXT_FEATURE_APP_TRANSPORT == 1
ZEXT_API const struct zext_loaned_transport_t *ZEXT_CALL
zext_transport_loan(const struct zext_owned_transport_t *this_);
ZEXT_API struct zext_moved_transport_t *ZEXT_CALL
zext_transport_move(struct zext_owned_transport_t *this_);
ZEXT_API void ZEXT_CALL
zext_transport_drop(struct zext_moved_transport_t *this_);
#endif

/* segment-sender */
#if defined(ZEXT_FEATURE_SEGMENT_SENDER) && ZEXT_FEATURE_SEGMENT_SENDER == 1
ZEXT_API const struct zext_loaned_segment_sender_t *ZEXT_CALL
zext_segment_sender_loan(const struct zext_owned_segment_sender_t *this_);
ZEXT_API struct zext_loaned_segment_sender_t *ZEXT_CALL
zext_segment_sender_loan_mut(struct zext_owned_segment_sender_t *this_);
ZEXT_API struct zext_moved_segment_sender_t *ZEXT_CALL
zext_segment_sender_move(struct zext_owned_segment_sender_t *this_);
ZEXT_API void ZEXT_CALL
zext_segment_sender_drop(struct zext_moved_segment_sender_t *this_);
#endif

/* remote-declaration-watch or declarations-synced-event */
#if (defined(ZEXT_FEATURE_REMOTE_DECLARATION_WATCH) && \
     ZEXT_FEATURE_REMOTE_DECLARATION_WATCH == 1) || \
    (defined(ZEXT_FEATURE_DECLARATIONS_SYNCED_EVENT) && \
     ZEXT_FEATURE_DECLARATIONS_SYNCED_EVENT == 1)
ZEXT_API const struct zext_loaned_declaration_listener_t *ZEXT_CALL
zext_declaration_listener_loan(
    const struct zext_owned_declaration_listener_t *listener);
ZEXT_API struct zext_moved_declaration_listener_t *ZEXT_CALL
zext_declaration_listener_move(struct zext_owned_declaration_listener_t *listener);
ZEXT_API void ZEXT_CALL zext_declaration_listener_drop(
    struct zext_moved_declaration_listener_t *listener);
#endif

/* link-event-cause */
#if defined(Z_FEATURE_CONNECTIVITY) && Z_FEATURE_CONNECTIVITY == 1 && \
    defined(ZEXT_FEATURE_LINK_EVENT_CAUSE) && ZEXT_FEATURE_LINK_EVENT_CAUSE == 1
ZEXT_API const struct zext_loaned_link_event_with_cause_t *ZEXT_CALL
zext_link_event_with_cause_loan(const struct zext_owned_link_event_with_cause_t *this_);
ZEXT_API struct zext_moved_link_event_with_cause_t *ZEXT_CALL
zext_link_event_with_cause_move(struct zext_owned_link_event_with_cause_t *this_);
ZEXT_API void ZEXT_CALL
zext_link_event_with_cause_drop(struct zext_moved_link_event_with_cause_t *this_);
#endif

/* placed-channels */
#if defined(ZEXT_FEATURE_PLACED_CHANNELS) && ZEXT_FEATURE_PLACED_CHANNELS == 1
ZEXT_API const struct zext_loaned_channel_sample_t *ZEXT_CALL
zext_channel_sample_loan(const struct zext_owned_channel_sample_t *this_);
ZEXT_API struct zext_moved_channel_sample_t *ZEXT_CALL
zext_channel_sample_move(struct zext_owned_channel_sample_t *this_);
ZEXT_API void ZEXT_CALL
zext_channel_sample_drop(struct zext_moved_channel_sample_t *this_);
#endif

/* placed-channels with Z_FEATURE_QUERYABLE */
#if defined(ZEXT_FEATURE_PLACED_CHANNELS) && ZEXT_FEATURE_PLACED_CHANNELS == 1 && \
    defined(Z_FEATURE_QUERYABLE) && Z_FEATURE_QUERYABLE == 1
ZEXT_API const struct zext_loaned_channel_query_t *ZEXT_CALL
zext_channel_query_loan(const struct zext_owned_channel_query_t *this_);
ZEXT_API struct zext_moved_channel_query_t *ZEXT_CALL
zext_channel_query_move(struct zext_owned_channel_query_t *this_);
ZEXT_API void ZEXT_CALL
zext_channel_query_drop(struct zext_moved_channel_query_t *this_);
#endif

/* placed-channels with Z_FEATURE_QUERY */
#if defined(ZEXT_FEATURE_PLACED_CHANNELS) && ZEXT_FEATURE_PLACED_CHANNELS == 1 && \
    defined(Z_FEATURE_QUERY) && Z_FEATURE_QUERY == 1
ZEXT_API const struct zext_loaned_channel_reply_t *ZEXT_CALL
zext_channel_reply_loan(const struct zext_owned_channel_reply_t *this_);
ZEXT_API struct zext_moved_channel_reply_t *ZEXT_CALL
zext_channel_reply_move(struct zext_owned_channel_reply_t *this_);
ZEXT_API void ZEXT_CALL
zext_channel_reply_drop(struct zext_moved_channel_reply_t *this_);
#endif

/* time-base */
#if defined(ZEXT_FEATURE_TIME_BASE) && ZEXT_FEATURE_TIME_BASE == 1
ZEXT_API const struct zext_loaned_time_base_t *ZEXT_CALL
zext_time_base_loan(const struct zext_owned_time_base_t *this_);
ZEXT_API struct zext_moved_time_base_t *ZEXT_CALL
zext_time_base_move(struct zext_owned_time_base_t *this_);
ZEXT_API void ZEXT_CALL
zext_time_base_drop(struct zext_moved_time_base_t *this_);
#endif

/* entropy-source */
#if defined(ZEXT_FEATURE_ENTROPY_SOURCE) && ZEXT_FEATURE_ENTROPY_SOURCE == 1
ZEXT_API const struct zext_loaned_entropy_t *ZEXT_CALL
zext_entropy_loan(const struct zext_owned_entropy_t *this_);
ZEXT_API struct zext_moved_entropy_t *ZEXT_CALL
zext_entropy_move(struct zext_owned_entropy_t *this_);
ZEXT_API void ZEXT_CALL
zext_entropy_drop(struct zext_moved_entropy_t *this_);
#endif

/* e2e-sender */
#if defined(ZEXT_FEATURE_E2E_SENDER) && ZEXT_FEATURE_E2E_SENDER == 1
ZEXT_API const struct zext_loaned_e2e_sender_t *ZEXT_CALL
zext_e2e_sender_loan(const struct zext_owned_e2e_sender_t *this_);
ZEXT_API struct zext_loaned_e2e_sender_t *ZEXT_CALL
zext_e2e_sender_loan_mut(struct zext_owned_e2e_sender_t *this_);
ZEXT_API struct zext_moved_e2e_sender_t *ZEXT_CALL
zext_e2e_sender_move(struct zext_owned_e2e_sender_t *this_);
ZEXT_API void ZEXT_CALL
zext_e2e_sender_drop(struct zext_moved_e2e_sender_t *this_);
#endif

/* e2e-receiver */
#if defined(ZEXT_FEATURE_E2E_RECEIVER) && ZEXT_FEATURE_E2E_RECEIVER == 1
ZEXT_API const struct zext_loaned_e2e_receiver_t *ZEXT_CALL
zext_e2e_receiver_loan(const struct zext_owned_e2e_receiver_t *this_);
ZEXT_API struct zext_moved_e2e_receiver_t *ZEXT_CALL
zext_e2e_receiver_move(struct zext_owned_e2e_receiver_t *this_);
ZEXT_API void ZEXT_CALL
zext_e2e_receiver_drop(struct zext_moved_e2e_receiver_t *this_);
#endif

/* e2e-supervision */
#if defined(ZEXT_FEATURE_E2E_SUPERVISION) && ZEXT_FEATURE_E2E_SUPERVISION == 1
ZEXT_API const struct zext_loaned_stream_supervisor_t *ZEXT_CALL
zext_stream_supervisor_loan(const struct zext_owned_stream_supervisor_t *this_);
ZEXT_API struct zext_loaned_stream_supervisor_t *ZEXT_CALL
zext_stream_supervisor_loan_mut(struct zext_owned_stream_supervisor_t *this_);
ZEXT_API struct zext_moved_stream_supervisor_t *ZEXT_CALL
zext_stream_supervisor_move(struct zext_owned_stream_supervisor_t *this_);
ZEXT_API void ZEXT_CALL
zext_stream_supervisor_drop(struct zext_moved_stream_supervisor_t *this_);
#endif

/* replay-cache */
#if defined(ZEXT_FEATURE_REPLAY_CACHE) && ZEXT_FEATURE_REPLAY_CACHE == 1
ZEXT_API const struct zext_loaned_replay_publisher_t *ZEXT_CALL
zext_replay_publisher_loan(const struct zext_owned_replay_publisher_t *this_);
ZEXT_API struct zext_moved_replay_publisher_t *ZEXT_CALL
zext_replay_publisher_move(struct zext_owned_replay_publisher_t *this_);
ZEXT_API void ZEXT_CALL
zext_replay_publisher_drop(struct zext_moved_replay_publisher_t *this_);
ZEXT_API const struct zext_loaned_replay_subscriber_t *ZEXT_CALL
zext_replay_subscriber_loan(const struct zext_owned_replay_subscriber_t *this_);
ZEXT_API struct zext_moved_replay_subscriber_t *ZEXT_CALL
zext_replay_subscriber_move(struct zext_owned_replay_subscriber_t *this_);
ZEXT_API void ZEXT_CALL
zext_replay_subscriber_drop(struct zext_moved_replay_subscriber_t *this_);
#endif

/* transfer-receiver */
#if defined(ZEXT_FEATURE_TRANSFER_RECEIVER) && ZEXT_FEATURE_TRANSFER_RECEIVER == 1
ZEXT_API const struct zext_loaned_transfer_receiver_t *ZEXT_CALL
zext_transfer_receiver_loan(const struct zext_owned_transfer_receiver_t *this_);
ZEXT_API struct zext_loaned_transfer_receiver_t *ZEXT_CALL
zext_transfer_receiver_loan_mut(struct zext_owned_transfer_receiver_t *this_);
ZEXT_API struct zext_moved_transfer_receiver_t *ZEXT_CALL
zext_transfer_receiver_move(struct zext_owned_transfer_receiver_t *this_);
ZEXT_API void ZEXT_CALL
zext_transfer_receiver_drop(struct zext_moved_transfer_receiver_t *this_);
#endif

/* transfer-sender */
#if defined(ZEXT_FEATURE_TRANSFER_SENDER) && ZEXT_FEATURE_TRANSFER_SENDER == 1
ZEXT_API const struct zext_loaned_transfer_sender_t *ZEXT_CALL
zext_transfer_sender_loan(const struct zext_owned_transfer_sender_t *this_);
ZEXT_API struct zext_loaned_transfer_sender_t *ZEXT_CALL
zext_transfer_sender_loan_mut(struct zext_owned_transfer_sender_t *this_);
ZEXT_API struct zext_moved_transfer_sender_t *ZEXT_CALL
zext_transfer_sender_move(struct zext_owned_transfer_sender_t *this_);
ZEXT_API void ZEXT_CALL
zext_transfer_sender_drop(struct zext_moved_transfer_sender_t *this_);
#endif

/* transfer-endpoint */
#if defined(ZEXT_FEATURE_TRANSFER_ENDPOINT) && ZEXT_FEATURE_TRANSFER_ENDPOINT == 1
ZEXT_API const struct zext_loaned_transfer_endpoint_t *ZEXT_CALL
zext_transfer_endpoint_loan(const struct zext_owned_transfer_endpoint_t *this_);
ZEXT_API struct zext_moved_transfer_endpoint_t *ZEXT_CALL
zext_transfer_endpoint_move(struct zext_owned_transfer_endpoint_t *this_);
ZEXT_API void ZEXT_CALL
zext_transfer_endpoint_drop(struct zext_moved_transfer_endpoint_t *this_);
#endif

/* message-catalog */
#if defined(ZEXT_FEATURE_MESSAGE_CATALOG) && ZEXT_FEATURE_MESSAGE_CATALOG == 1
ZEXT_API const struct zext_loaned_message_catalog_t *ZEXT_CALL
zext_message_catalog_loan(const struct zext_owned_message_catalog_t *this_);
ZEXT_API struct zext_moved_message_catalog_t *ZEXT_CALL
zext_message_catalog_move(struct zext_owned_message_catalog_t *this_);
ZEXT_API void ZEXT_CALL
zext_message_catalog_drop(struct zext_moved_message_catalog_t *this_);
#endif

/* instance-key */
#if defined(ZEXT_FEATURE_INSTANCE_KEY) && ZEXT_FEATURE_INSTANCE_KEY == 1
ZEXT_API const struct zext_loaned_instance_keyer_t *ZEXT_CALL
zext_instance_keyer_loan(const struct zext_owned_instance_keyer_t *this_);
ZEXT_API struct zext_loaned_instance_keyer_t *ZEXT_CALL
zext_instance_keyer_loan_mut(struct zext_owned_instance_keyer_t *this_);
ZEXT_API struct zext_moved_instance_keyer_t *ZEXT_CALL
zext_instance_keyer_move(struct zext_owned_instance_keyer_t *this_);
ZEXT_API void ZEXT_CALL
zext_instance_keyer_drop(struct zext_moved_instance_keyer_t *this_);
#endif

/* message-payload */
#if defined(ZEXT_FEATURE_MESSAGE_PAYLOAD) && ZEXT_FEATURE_MESSAGE_PAYLOAD == 1
ZEXT_API const struct zext_loaned_payload_schema_t *ZEXT_CALL
zext_payload_schema_loan(const struct zext_owned_payload_schema_t *this_);
ZEXT_API struct zext_moved_payload_schema_t *ZEXT_CALL
zext_payload_schema_move(struct zext_owned_payload_schema_t *this_);
ZEXT_API void ZEXT_CALL
zext_payload_schema_drop(struct zext_moved_payload_schema_t *this_);
ZEXT_API const struct zext_loaned_message_payload_t *ZEXT_CALL
zext_message_payload_loan(const struct zext_owned_message_payload_t *this_);
ZEXT_API struct zext_loaned_message_payload_t *ZEXT_CALL
zext_message_payload_loan_mut(struct zext_owned_message_payload_t *this_);
ZEXT_API struct zext_moved_message_payload_t *ZEXT_CALL
zext_message_payload_move(struct zext_owned_message_payload_t *this_);
ZEXT_API void ZEXT_CALL
zext_message_payload_drop(struct zext_moved_message_payload_t *this_);
#endif

#ifdef __cplusplus
}
#endif

/* transport: app-transport */
static inline const struct zext_loaned_transport_t *
zext_internal_generic_transport_loan(const struct zext_owned_transport_t *this_) {
#if defined(ZEXT_FEATURE_APP_TRANSPORT) && ZEXT_FEATURE_APP_TRANSPORT == 1
  return zext_transport_loan(this_);
#else
  return (const struct zext_loaned_transport_t *)(const void *)this_;
#endif
}
static inline struct zext_moved_transport_t *
zext_internal_generic_transport_move(struct zext_owned_transport_t *this_) {
#if defined(ZEXT_FEATURE_APP_TRANSPORT) && ZEXT_FEATURE_APP_TRANSPORT == 1
  return zext_transport_move(this_);
#else
  return (struct zext_moved_transport_t *)(void *)this_;
#endif
}
static inline void
zext_internal_generic_transport_drop(struct zext_moved_transport_t *this_) {
#if defined(ZEXT_FEATURE_APP_TRANSPORT) && ZEXT_FEATURE_APP_TRANSPORT == 1
  zext_transport_drop(this_);
#else
  (void)this_;
#endif
}

/* segment sender: segment-sender */
static inline const struct zext_loaned_segment_sender_t *
zext_internal_generic_segment_sender_loan(const struct zext_owned_segment_sender_t *this_) {
#if defined(ZEXT_FEATURE_SEGMENT_SENDER) && ZEXT_FEATURE_SEGMENT_SENDER == 1
  return zext_segment_sender_loan(this_);
#else
  return (const struct zext_loaned_segment_sender_t *)(const void *)this_;
#endif
}
static inline struct zext_loaned_segment_sender_t *
zext_internal_generic_segment_sender_loan_mut(struct zext_owned_segment_sender_t *this_) {
#if defined(ZEXT_FEATURE_SEGMENT_SENDER) && ZEXT_FEATURE_SEGMENT_SENDER == 1
  return zext_segment_sender_loan_mut(this_);
#else
  return (struct zext_loaned_segment_sender_t *)(void *)this_;
#endif
}
static inline struct zext_moved_segment_sender_t *
zext_internal_generic_segment_sender_move(struct zext_owned_segment_sender_t *this_) {
#if defined(ZEXT_FEATURE_SEGMENT_SENDER) && ZEXT_FEATURE_SEGMENT_SENDER == 1
  return zext_segment_sender_move(this_);
#else
  return (struct zext_moved_segment_sender_t *)(void *)this_;
#endif
}
static inline void
zext_internal_generic_segment_sender_drop(struct zext_moved_segment_sender_t *this_) {
#if defined(ZEXT_FEATURE_SEGMENT_SENDER) && ZEXT_FEATURE_SEGMENT_SENDER == 1
  zext_segment_sender_drop(this_);
#else
  (void)this_;
#endif
}

/* channel sample: placed-channels */
static inline const struct zext_loaned_channel_sample_t *
zext_internal_generic_channel_sample_loan(const struct zext_owned_channel_sample_t *this_) {
#if defined(ZEXT_FEATURE_PLACED_CHANNELS) && ZEXT_FEATURE_PLACED_CHANNELS == 1
  return zext_channel_sample_loan(this_);
#else
  return (const struct zext_loaned_channel_sample_t *)(const void *)this_;
#endif
}
static inline struct zext_moved_channel_sample_t *
zext_internal_generic_channel_sample_move(struct zext_owned_channel_sample_t *this_) {
#if defined(ZEXT_FEATURE_PLACED_CHANNELS) && ZEXT_FEATURE_PLACED_CHANNELS == 1
  return zext_channel_sample_move(this_);
#else
  return (struct zext_moved_channel_sample_t *)(void *)this_;
#endif
}
static inline void
zext_internal_generic_channel_sample_drop(struct zext_moved_channel_sample_t *this_) {
#if defined(ZEXT_FEATURE_PLACED_CHANNELS) && ZEXT_FEATURE_PLACED_CHANNELS == 1
  zext_channel_sample_drop(this_);
#else
  (void)this_;
#endif
}

/* channel query: placed-channels with Z_FEATURE_QUERYABLE */
static inline const struct zext_loaned_channel_query_t *
zext_internal_generic_channel_query_loan(const struct zext_owned_channel_query_t *this_) {
#if defined(ZEXT_FEATURE_PLACED_CHANNELS) && ZEXT_FEATURE_PLACED_CHANNELS == 1 && \
    defined(Z_FEATURE_QUERYABLE) && Z_FEATURE_QUERYABLE == 1
  return zext_channel_query_loan(this_);
#else
  return (const struct zext_loaned_channel_query_t *)(const void *)this_;
#endif
}
static inline struct zext_moved_channel_query_t *
zext_internal_generic_channel_query_move(struct zext_owned_channel_query_t *this_) {
#if defined(ZEXT_FEATURE_PLACED_CHANNELS) && ZEXT_FEATURE_PLACED_CHANNELS == 1 && \
    defined(Z_FEATURE_QUERYABLE) && Z_FEATURE_QUERYABLE == 1
  return zext_channel_query_move(this_);
#else
  return (struct zext_moved_channel_query_t *)(void *)this_;
#endif
}
static inline void
zext_internal_generic_channel_query_drop(struct zext_moved_channel_query_t *this_) {
#if defined(ZEXT_FEATURE_PLACED_CHANNELS) && ZEXT_FEATURE_PLACED_CHANNELS == 1 && \
    defined(Z_FEATURE_QUERYABLE) && Z_FEATURE_QUERYABLE == 1
  zext_channel_query_drop(this_);
#else
  (void)this_;
#endif
}

/* channel reply: placed-channels with Z_FEATURE_QUERY */
static inline const struct zext_loaned_channel_reply_t *
zext_internal_generic_channel_reply_loan(const struct zext_owned_channel_reply_t *this_) {
#if defined(ZEXT_FEATURE_PLACED_CHANNELS) && ZEXT_FEATURE_PLACED_CHANNELS == 1 && \
    defined(Z_FEATURE_QUERY) && Z_FEATURE_QUERY == 1
  return zext_channel_reply_loan(this_);
#else
  return (const struct zext_loaned_channel_reply_t *)(const void *)this_;
#endif
}
static inline struct zext_moved_channel_reply_t *
zext_internal_generic_channel_reply_move(struct zext_owned_channel_reply_t *this_) {
#if defined(ZEXT_FEATURE_PLACED_CHANNELS) && ZEXT_FEATURE_PLACED_CHANNELS == 1 && \
    defined(Z_FEATURE_QUERY) && Z_FEATURE_QUERY == 1
  return zext_channel_reply_move(this_);
#else
  return (struct zext_moved_channel_reply_t *)(void *)this_;
#endif
}
static inline void
zext_internal_generic_channel_reply_drop(struct zext_moved_channel_reply_t *this_) {
#if defined(ZEXT_FEATURE_PLACED_CHANNELS) && ZEXT_FEATURE_PLACED_CHANNELS == 1 && \
    defined(Z_FEATURE_QUERY) && Z_FEATURE_QUERY == 1
  zext_channel_reply_drop(this_);
#else
  (void)this_;
#endif
}

/* time base: time-base */
static inline const struct zext_loaned_time_base_t *
zext_internal_generic_time_base_loan(const struct zext_owned_time_base_t *this_) {
#if defined(ZEXT_FEATURE_TIME_BASE) && ZEXT_FEATURE_TIME_BASE == 1
  return zext_time_base_loan(this_);
#else
  return (const struct zext_loaned_time_base_t *)(const void *)this_;
#endif
}
static inline struct zext_moved_time_base_t *
zext_internal_generic_time_base_move(struct zext_owned_time_base_t *this_) {
#if defined(ZEXT_FEATURE_TIME_BASE) && ZEXT_FEATURE_TIME_BASE == 1
  return zext_time_base_move(this_);
#else
  return (struct zext_moved_time_base_t *)(void *)this_;
#endif
}
static inline void
zext_internal_generic_time_base_drop(struct zext_moved_time_base_t *this_) {
#if defined(ZEXT_FEATURE_TIME_BASE) && ZEXT_FEATURE_TIME_BASE == 1
  zext_time_base_drop(this_);
#else
  (void)this_;
#endif
}

/* entropy source: entropy-source */
static inline const struct zext_loaned_entropy_t *
zext_internal_generic_entropy_loan(const struct zext_owned_entropy_t *this_) {
#if defined(ZEXT_FEATURE_ENTROPY_SOURCE) && ZEXT_FEATURE_ENTROPY_SOURCE == 1
  return zext_entropy_loan(this_);
#else
  return (const struct zext_loaned_entropy_t *)(const void *)this_;
#endif
}
static inline struct zext_moved_entropy_t *
zext_internal_generic_entropy_move(struct zext_owned_entropy_t *this_) {
#if defined(ZEXT_FEATURE_ENTROPY_SOURCE) && ZEXT_FEATURE_ENTROPY_SOURCE == 1
  return zext_entropy_move(this_);
#else
  return (struct zext_moved_entropy_t *)(void *)this_;
#endif
}
static inline void
zext_internal_generic_entropy_drop(struct zext_moved_entropy_t *this_) {
#if defined(ZEXT_FEATURE_ENTROPY_SOURCE) && ZEXT_FEATURE_ENTROPY_SOURCE == 1
  zext_entropy_drop(this_);
#else
  (void)this_;
#endif
}

/* closure supervision: supervision */
static inline const struct zext_loaned_closure_supervision_t *
zext_internal_generic_closure_supervision_loan(const struct zext_owned_closure_supervision_t *this_) {
#if defined(ZEXT_FEATURE_SUPERVISION) && ZEXT_FEATURE_SUPERVISION == 1
  return zext_closure_supervision_loan(this_);
#else
  return (const struct zext_loaned_closure_supervision_t *)(const void *)this_;
#endif
}
static inline struct zext_moved_closure_supervision_t *
zext_internal_generic_closure_supervision_move(struct zext_owned_closure_supervision_t *this_) {
#if defined(ZEXT_FEATURE_SUPERVISION) && ZEXT_FEATURE_SUPERVISION == 1
  return zext_closure_supervision_move(this_);
#else
  return (struct zext_moved_closure_supervision_t *)(void *)this_;
#endif
}
static inline void
zext_internal_generic_closure_supervision_drop(struct zext_moved_closure_supervision_t *this_) {
#if defined(ZEXT_FEATURE_SUPERVISION) && ZEXT_FEATURE_SUPERVISION == 1
  zext_closure_supervision_drop(this_);
#else
  (void)this_;
#endif
}

/* closure declaration event: remote-declaration-watch or declarations-synced-event */
static inline const struct zext_loaned_closure_declaration_event_t *
zext_internal_generic_closure_declaration_event_loan(const struct zext_owned_closure_declaration_event_t *this_) {
#if (defined(ZEXT_FEATURE_REMOTE_DECLARATION_WATCH) && \
     ZEXT_FEATURE_REMOTE_DECLARATION_WATCH == 1) || \
    (defined(ZEXT_FEATURE_DECLARATIONS_SYNCED_EVENT) && \
     ZEXT_FEATURE_DECLARATIONS_SYNCED_EVENT == 1)
  return zext_closure_declaration_event_loan(this_);
#else
  return (const struct zext_loaned_closure_declaration_event_t *)(const void *)this_;
#endif
}
static inline struct zext_moved_closure_declaration_event_t *
zext_internal_generic_closure_declaration_event_move(struct zext_owned_closure_declaration_event_t *this_) {
#if (defined(ZEXT_FEATURE_REMOTE_DECLARATION_WATCH) && \
     ZEXT_FEATURE_REMOTE_DECLARATION_WATCH == 1) || \
    (defined(ZEXT_FEATURE_DECLARATIONS_SYNCED_EVENT) && \
     ZEXT_FEATURE_DECLARATIONS_SYNCED_EVENT == 1)
  return zext_closure_declaration_event_move(this_);
#else
  return (struct zext_moved_closure_declaration_event_t *)(void *)this_;
#endif
}
static inline void
zext_internal_generic_closure_declaration_event_drop(struct zext_moved_closure_declaration_event_t *this_) {
#if (defined(ZEXT_FEATURE_REMOTE_DECLARATION_WATCH) && \
     ZEXT_FEATURE_REMOTE_DECLARATION_WATCH == 1) || \
    (defined(ZEXT_FEATURE_DECLARATIONS_SYNCED_EVENT) && \
     ZEXT_FEATURE_DECLARATIONS_SYNCED_EVENT == 1)
  zext_closure_declaration_event_drop(this_);
#else
  (void)this_;
#endif
}

/* declaration listener: remote-declaration-watch or declarations-synced-event */
static inline const struct zext_loaned_declaration_listener_t *
zext_internal_generic_declaration_listener_loan(const struct zext_owned_declaration_listener_t *this_) {
#if (defined(ZEXT_FEATURE_REMOTE_DECLARATION_WATCH) && \
     ZEXT_FEATURE_REMOTE_DECLARATION_WATCH == 1) || \
    (defined(ZEXT_FEATURE_DECLARATIONS_SYNCED_EVENT) && \
     ZEXT_FEATURE_DECLARATIONS_SYNCED_EVENT == 1)
  return zext_declaration_listener_loan(this_);
#else
  return (const struct zext_loaned_declaration_listener_t *)(const void *)this_;
#endif
}
static inline struct zext_moved_declaration_listener_t *
zext_internal_generic_declaration_listener_move(struct zext_owned_declaration_listener_t *this_) {
#if (defined(ZEXT_FEATURE_REMOTE_DECLARATION_WATCH) && \
     ZEXT_FEATURE_REMOTE_DECLARATION_WATCH == 1) || \
    (defined(ZEXT_FEATURE_DECLARATIONS_SYNCED_EVENT) && \
     ZEXT_FEATURE_DECLARATIONS_SYNCED_EVENT == 1)
  return zext_declaration_listener_move(this_);
#else
  return (struct zext_moved_declaration_listener_t *)(void *)this_;
#endif
}
static inline void
zext_internal_generic_declaration_listener_drop(struct zext_moved_declaration_listener_t *this_) {
#if (defined(ZEXT_FEATURE_REMOTE_DECLARATION_WATCH) && \
     ZEXT_FEATURE_REMOTE_DECLARATION_WATCH == 1) || \
    (defined(ZEXT_FEATURE_DECLARATIONS_SYNCED_EVENT) && \
     ZEXT_FEATURE_DECLARATIONS_SYNCED_EVENT == 1)
  zext_declaration_listener_drop(this_);
#else
  (void)this_;
#endif
}

/* closure link event with cause: link-event-cause */
static inline const struct zext_loaned_closure_link_event_with_cause_t *
zext_internal_generic_closure_link_event_with_cause_loan(const struct zext_owned_closure_link_event_with_cause_t *this_) {
#if defined(Z_FEATURE_CONNECTIVITY) && Z_FEATURE_CONNECTIVITY == 1 && \
    defined(ZEXT_FEATURE_LINK_EVENT_CAUSE) && ZEXT_FEATURE_LINK_EVENT_CAUSE == 1
  return zext_closure_link_event_with_cause_loan(this_);
#else
  return (const struct zext_loaned_closure_link_event_with_cause_t *)(const void *)this_;
#endif
}
static inline struct zext_moved_closure_link_event_with_cause_t *
zext_internal_generic_closure_link_event_with_cause_move(struct zext_owned_closure_link_event_with_cause_t *this_) {
#if defined(Z_FEATURE_CONNECTIVITY) && Z_FEATURE_CONNECTIVITY == 1 && \
    defined(ZEXT_FEATURE_LINK_EVENT_CAUSE) && ZEXT_FEATURE_LINK_EVENT_CAUSE == 1
  return zext_closure_link_event_with_cause_move(this_);
#else
  return (struct zext_moved_closure_link_event_with_cause_t *)(void *)this_;
#endif
}
static inline void
zext_internal_generic_closure_link_event_with_cause_drop(struct zext_moved_closure_link_event_with_cause_t *this_) {
#if defined(Z_FEATURE_CONNECTIVITY) && Z_FEATURE_CONNECTIVITY == 1 && \
    defined(ZEXT_FEATURE_LINK_EVENT_CAUSE) && ZEXT_FEATURE_LINK_EVENT_CAUSE == 1
  zext_closure_link_event_with_cause_drop(this_);
#else
  (void)this_;
#endif
}

/* link event with cause: link-event-cause */
static inline const struct zext_loaned_link_event_with_cause_t *
zext_internal_generic_link_event_with_cause_loan(const struct zext_owned_link_event_with_cause_t *this_) {
#if defined(Z_FEATURE_CONNECTIVITY) && Z_FEATURE_CONNECTIVITY == 1 && \
    defined(ZEXT_FEATURE_LINK_EVENT_CAUSE) && ZEXT_FEATURE_LINK_EVENT_CAUSE == 1
  return zext_link_event_with_cause_loan(this_);
#else
  return (const struct zext_loaned_link_event_with_cause_t *)(const void *)this_;
#endif
}
static inline struct zext_moved_link_event_with_cause_t *
zext_internal_generic_link_event_with_cause_move(struct zext_owned_link_event_with_cause_t *this_) {
#if defined(Z_FEATURE_CONNECTIVITY) && Z_FEATURE_CONNECTIVITY == 1 && \
    defined(ZEXT_FEATURE_LINK_EVENT_CAUSE) && ZEXT_FEATURE_LINK_EVENT_CAUSE == 1
  return zext_link_event_with_cause_move(this_);
#else
  return (struct zext_moved_link_event_with_cause_t *)(void *)this_;
#endif
}
static inline void
zext_internal_generic_link_event_with_cause_drop(struct zext_moved_link_event_with_cause_t *this_) {
#if defined(Z_FEATURE_CONNECTIVITY) && Z_FEATURE_CONNECTIVITY == 1 && \
    defined(ZEXT_FEATURE_LINK_EVENT_CAUSE) && ZEXT_FEATURE_LINK_EVENT_CAUSE == 1
  zext_link_event_with_cause_drop(this_);
#else
  (void)this_;
#endif
}

/* e2e sender: e2e-sender */
static inline const struct zext_loaned_e2e_sender_t *
zext_internal_generic_e2e_sender_loan(const struct zext_owned_e2e_sender_t *this_) {
#if defined(ZEXT_FEATURE_E2E_SENDER) && ZEXT_FEATURE_E2E_SENDER == 1
  return zext_e2e_sender_loan(this_);
#else
  return (const struct zext_loaned_e2e_sender_t *)(const void *)this_;
#endif
}
static inline struct zext_loaned_e2e_sender_t *
zext_internal_generic_e2e_sender_loan_mut(struct zext_owned_e2e_sender_t *this_) {
#if defined(ZEXT_FEATURE_E2E_SENDER) && ZEXT_FEATURE_E2E_SENDER == 1
  return zext_e2e_sender_loan_mut(this_);
#else
  return (struct zext_loaned_e2e_sender_t *)(void *)this_;
#endif
}
static inline struct zext_moved_e2e_sender_t *
zext_internal_generic_e2e_sender_move(struct zext_owned_e2e_sender_t *this_) {
#if defined(ZEXT_FEATURE_E2E_SENDER) && ZEXT_FEATURE_E2E_SENDER == 1
  return zext_e2e_sender_move(this_);
#else
  return (struct zext_moved_e2e_sender_t *)(void *)this_;
#endif
}
static inline void
zext_internal_generic_e2e_sender_drop(struct zext_moved_e2e_sender_t *this_) {
#if defined(ZEXT_FEATURE_E2E_SENDER) && ZEXT_FEATURE_E2E_SENDER == 1
  zext_e2e_sender_drop(this_);
#else
  (void)this_;
#endif
}

/* e2e receiver: e2e-receiver */
static inline const struct zext_loaned_e2e_receiver_t *
zext_internal_generic_e2e_receiver_loan(const struct zext_owned_e2e_receiver_t *this_) {
#if defined(ZEXT_FEATURE_E2E_RECEIVER) && ZEXT_FEATURE_E2E_RECEIVER == 1
  return zext_e2e_receiver_loan(this_);
#else
  return (const struct zext_loaned_e2e_receiver_t *)(const void *)this_;
#endif
}
static inline struct zext_moved_e2e_receiver_t *
zext_internal_generic_e2e_receiver_move(struct zext_owned_e2e_receiver_t *this_) {
#if defined(ZEXT_FEATURE_E2E_RECEIVER) && ZEXT_FEATURE_E2E_RECEIVER == 1
  return zext_e2e_receiver_move(this_);
#else
  return (struct zext_moved_e2e_receiver_t *)(void *)this_;
#endif
}
static inline void
zext_internal_generic_e2e_receiver_drop(struct zext_moved_e2e_receiver_t *this_) {
#if defined(ZEXT_FEATURE_E2E_RECEIVER) && ZEXT_FEATURE_E2E_RECEIVER == 1
  zext_e2e_receiver_drop(this_);
#else
  (void)this_;
#endif
}

/* stream supervisor: e2e-supervision */
static inline const struct zext_loaned_stream_supervisor_t *
zext_internal_generic_stream_supervisor_loan(const struct zext_owned_stream_supervisor_t *this_) {
#if defined(ZEXT_FEATURE_E2E_SUPERVISION) && ZEXT_FEATURE_E2E_SUPERVISION == 1
  return zext_stream_supervisor_loan(this_);
#else
  return (const struct zext_loaned_stream_supervisor_t *)(const void *)this_;
#endif
}
static inline struct zext_loaned_stream_supervisor_t *
zext_internal_generic_stream_supervisor_loan_mut(struct zext_owned_stream_supervisor_t *this_) {
#if defined(ZEXT_FEATURE_E2E_SUPERVISION) && ZEXT_FEATURE_E2E_SUPERVISION == 1
  return zext_stream_supervisor_loan_mut(this_);
#else
  return (struct zext_loaned_stream_supervisor_t *)(void *)this_;
#endif
}
static inline struct zext_moved_stream_supervisor_t *
zext_internal_generic_stream_supervisor_move(struct zext_owned_stream_supervisor_t *this_) {
#if defined(ZEXT_FEATURE_E2E_SUPERVISION) && ZEXT_FEATURE_E2E_SUPERVISION == 1
  return zext_stream_supervisor_move(this_);
#else
  return (struct zext_moved_stream_supervisor_t *)(void *)this_;
#endif
}
static inline void
zext_internal_generic_stream_supervisor_drop(struct zext_moved_stream_supervisor_t *this_) {
#if defined(ZEXT_FEATURE_E2E_SUPERVISION) && ZEXT_FEATURE_E2E_SUPERVISION == 1
  zext_stream_supervisor_drop(this_);
#else
  (void)this_;
#endif
}

/* closure stream loss: e2e-supervision */
static inline const struct zext_loaned_closure_stream_loss_t *
zext_internal_generic_closure_stream_loss_loan(const struct zext_owned_closure_stream_loss_t *this_) {
#if defined(ZEXT_FEATURE_E2E_SUPERVISION) && ZEXT_FEATURE_E2E_SUPERVISION == 1
  return zext_closure_stream_loss_loan(this_);
#else
  return (const struct zext_loaned_closure_stream_loss_t *)(const void *)this_;
#endif
}
static inline struct zext_moved_closure_stream_loss_t *
zext_internal_generic_closure_stream_loss_move(struct zext_owned_closure_stream_loss_t *this_) {
#if defined(ZEXT_FEATURE_E2E_SUPERVISION) && ZEXT_FEATURE_E2E_SUPERVISION == 1
  return zext_closure_stream_loss_move(this_);
#else
  return (struct zext_moved_closure_stream_loss_t *)(void *)this_;
#endif
}
static inline void
zext_internal_generic_closure_stream_loss_drop(struct zext_moved_closure_stream_loss_t *this_) {
#if defined(ZEXT_FEATURE_E2E_SUPERVISION) && ZEXT_FEATURE_E2E_SUPERVISION == 1
  zext_closure_stream_loss_drop(this_);
#else
  (void)this_;
#endif
}

/* replay publisher: replay-cache */
static inline const struct zext_loaned_replay_publisher_t *
zext_internal_generic_replay_publisher_loan(const struct zext_owned_replay_publisher_t *this_) {
#if defined(ZEXT_FEATURE_REPLAY_CACHE) && ZEXT_FEATURE_REPLAY_CACHE == 1
  return zext_replay_publisher_loan(this_);
#else
  return (const struct zext_loaned_replay_publisher_t *)(const void *)this_;
#endif
}
static inline struct zext_moved_replay_publisher_t *
zext_internal_generic_replay_publisher_move(struct zext_owned_replay_publisher_t *this_) {
#if defined(ZEXT_FEATURE_REPLAY_CACHE) && ZEXT_FEATURE_REPLAY_CACHE == 1
  return zext_replay_publisher_move(this_);
#else
  return (struct zext_moved_replay_publisher_t *)(void *)this_;
#endif
}
static inline void
zext_internal_generic_replay_publisher_drop(struct zext_moved_replay_publisher_t *this_) {
#if defined(ZEXT_FEATURE_REPLAY_CACHE) && ZEXT_FEATURE_REPLAY_CACHE == 1
  zext_replay_publisher_drop(this_);
#else
  (void)this_;
#endif
}

/* replay subscriber: replay-cache */
static inline const struct zext_loaned_replay_subscriber_t *
zext_internal_generic_replay_subscriber_loan(const struct zext_owned_replay_subscriber_t *this_) {
#if defined(ZEXT_FEATURE_REPLAY_CACHE) && ZEXT_FEATURE_REPLAY_CACHE == 1
  return zext_replay_subscriber_loan(this_);
#else
  return (const struct zext_loaned_replay_subscriber_t *)(const void *)this_;
#endif
}
static inline struct zext_moved_replay_subscriber_t *
zext_internal_generic_replay_subscriber_move(struct zext_owned_replay_subscriber_t *this_) {
#if defined(ZEXT_FEATURE_REPLAY_CACHE) && ZEXT_FEATURE_REPLAY_CACHE == 1
  return zext_replay_subscriber_move(this_);
#else
  return (struct zext_moved_replay_subscriber_t *)(void *)this_;
#endif
}
static inline void
zext_internal_generic_replay_subscriber_drop(struct zext_moved_replay_subscriber_t *this_) {
#if defined(ZEXT_FEATURE_REPLAY_CACHE) && ZEXT_FEATURE_REPLAY_CACHE == 1
  zext_replay_subscriber_drop(this_);
#else
  (void)this_;
#endif
}

/* closure replay sample: replay-cache */
static inline const struct zext_loaned_closure_replay_sample_t *
zext_internal_generic_closure_replay_sample_loan(const struct zext_owned_closure_replay_sample_t *this_) {
#if defined(ZEXT_FEATURE_REPLAY_CACHE) && ZEXT_FEATURE_REPLAY_CACHE == 1
  return zext_closure_replay_sample_loan(this_);
#else
  return (const struct zext_loaned_closure_replay_sample_t *)(const void *)this_;
#endif
}
static inline struct zext_moved_closure_replay_sample_t *
zext_internal_generic_closure_replay_sample_move(struct zext_owned_closure_replay_sample_t *this_) {
#if defined(ZEXT_FEATURE_REPLAY_CACHE) && ZEXT_FEATURE_REPLAY_CACHE == 1
  return zext_closure_replay_sample_move(this_);
#else
  return (struct zext_moved_closure_replay_sample_t *)(void *)this_;
#endif
}
static inline void
zext_internal_generic_closure_replay_sample_drop(struct zext_moved_closure_replay_sample_t *this_) {
#if defined(ZEXT_FEATURE_REPLAY_CACHE) && ZEXT_FEATURE_REPLAY_CACHE == 1
  zext_closure_replay_sample_drop(this_);
#else
  (void)this_;
#endif
}

/* transfer receiver: transfer-receiver */
static inline const struct zext_loaned_transfer_receiver_t *
zext_internal_generic_transfer_receiver_loan(const struct zext_owned_transfer_receiver_t *this_) {
#if defined(ZEXT_FEATURE_TRANSFER_RECEIVER) && ZEXT_FEATURE_TRANSFER_RECEIVER == 1
  return zext_transfer_receiver_loan(this_);
#else
  return (const struct zext_loaned_transfer_receiver_t *)(const void *)this_;
#endif
}
static inline struct zext_loaned_transfer_receiver_t *
zext_internal_generic_transfer_receiver_loan_mut(struct zext_owned_transfer_receiver_t *this_) {
#if defined(ZEXT_FEATURE_TRANSFER_RECEIVER) && ZEXT_FEATURE_TRANSFER_RECEIVER == 1
  return zext_transfer_receiver_loan_mut(this_);
#else
  return (struct zext_loaned_transfer_receiver_t *)(void *)this_;
#endif
}
static inline struct zext_moved_transfer_receiver_t *
zext_internal_generic_transfer_receiver_move(struct zext_owned_transfer_receiver_t *this_) {
#if defined(ZEXT_FEATURE_TRANSFER_RECEIVER) && ZEXT_FEATURE_TRANSFER_RECEIVER == 1
  return zext_transfer_receiver_move(this_);
#else
  return (struct zext_moved_transfer_receiver_t *)(void *)this_;
#endif
}
static inline void
zext_internal_generic_transfer_receiver_drop(struct zext_moved_transfer_receiver_t *this_) {
#if defined(ZEXT_FEATURE_TRANSFER_RECEIVER) && ZEXT_FEATURE_TRANSFER_RECEIVER == 1
  zext_transfer_receiver_drop(this_);
#else
  (void)this_;
#endif
}

/* transfer sender: transfer-sender */
static inline const struct zext_loaned_transfer_sender_t *
zext_internal_generic_transfer_sender_loan(const struct zext_owned_transfer_sender_t *this_) {
#if defined(ZEXT_FEATURE_TRANSFER_SENDER) && ZEXT_FEATURE_TRANSFER_SENDER == 1
  return zext_transfer_sender_loan(this_);
#else
  return (const struct zext_loaned_transfer_sender_t *)(const void *)this_;
#endif
}
static inline struct zext_loaned_transfer_sender_t *
zext_internal_generic_transfer_sender_loan_mut(struct zext_owned_transfer_sender_t *this_) {
#if defined(ZEXT_FEATURE_TRANSFER_SENDER) && ZEXT_FEATURE_TRANSFER_SENDER == 1
  return zext_transfer_sender_loan_mut(this_);
#else
  return (struct zext_loaned_transfer_sender_t *)(void *)this_;
#endif
}
static inline struct zext_moved_transfer_sender_t *
zext_internal_generic_transfer_sender_move(struct zext_owned_transfer_sender_t *this_) {
#if defined(ZEXT_FEATURE_TRANSFER_SENDER) && ZEXT_FEATURE_TRANSFER_SENDER == 1
  return zext_transfer_sender_move(this_);
#else
  return (struct zext_moved_transfer_sender_t *)(void *)this_;
#endif
}
static inline void
zext_internal_generic_transfer_sender_drop(struct zext_moved_transfer_sender_t *this_) {
#if defined(ZEXT_FEATURE_TRANSFER_SENDER) && ZEXT_FEATURE_TRANSFER_SENDER == 1
  zext_transfer_sender_drop(this_);
#else
  (void)this_;
#endif
}

/* transfer endpoint: transfer-endpoint */
static inline const struct zext_loaned_transfer_endpoint_t *
zext_internal_generic_transfer_endpoint_loan(const struct zext_owned_transfer_endpoint_t *this_) {
#if defined(ZEXT_FEATURE_TRANSFER_ENDPOINT) && ZEXT_FEATURE_TRANSFER_ENDPOINT == 1
  return zext_transfer_endpoint_loan(this_);
#else
  return (const struct zext_loaned_transfer_endpoint_t *)(const void *)this_;
#endif
}
static inline struct zext_moved_transfer_endpoint_t *
zext_internal_generic_transfer_endpoint_move(struct zext_owned_transfer_endpoint_t *this_) {
#if defined(ZEXT_FEATURE_TRANSFER_ENDPOINT) && ZEXT_FEATURE_TRANSFER_ENDPOINT == 1
  return zext_transfer_endpoint_move(this_);
#else
  return (struct zext_moved_transfer_endpoint_t *)(void *)this_;
#endif
}
static inline void
zext_internal_generic_transfer_endpoint_drop(struct zext_moved_transfer_endpoint_t *this_) {
#if defined(ZEXT_FEATURE_TRANSFER_ENDPOINT) && ZEXT_FEATURE_TRANSFER_ENDPOINT == 1
  zext_transfer_endpoint_drop(this_);
#else
  (void)this_;
#endif
}

/* closure transfer: transfer-receiver */
static inline const struct zext_loaned_closure_transfer_t *
zext_internal_generic_closure_transfer_loan(const struct zext_owned_closure_transfer_t *this_) {
#if defined(ZEXT_FEATURE_TRANSFER_RECEIVER) && ZEXT_FEATURE_TRANSFER_RECEIVER == 1
  return zext_closure_transfer_loan(this_);
#else
  return (const struct zext_loaned_closure_transfer_t *)(const void *)this_;
#endif
}
static inline struct zext_moved_closure_transfer_t *
zext_internal_generic_closure_transfer_move(struct zext_owned_closure_transfer_t *this_) {
#if defined(ZEXT_FEATURE_TRANSFER_RECEIVER) && ZEXT_FEATURE_TRANSFER_RECEIVER == 1
  return zext_closure_transfer_move(this_);
#else
  return (struct zext_moved_closure_transfer_t *)(void *)this_;
#endif
}
static inline void
zext_internal_generic_closure_transfer_drop(struct zext_moved_closure_transfer_t *this_) {
#if defined(ZEXT_FEATURE_TRANSFER_RECEIVER) && ZEXT_FEATURE_TRANSFER_RECEIVER == 1
  zext_closure_transfer_drop(this_);
#else
  (void)this_;
#endif
}

/* message catalog: message-catalog */
static inline const struct zext_loaned_message_catalog_t *
zext_internal_generic_message_catalog_loan(const struct zext_owned_message_catalog_t *this_) {
#if defined(ZEXT_FEATURE_MESSAGE_CATALOG) && ZEXT_FEATURE_MESSAGE_CATALOG == 1
  return zext_message_catalog_loan(this_);
#else
  return (const struct zext_loaned_message_catalog_t *)(const void *)this_;
#endif
}
static inline struct zext_moved_message_catalog_t *
zext_internal_generic_message_catalog_move(struct zext_owned_message_catalog_t *this_) {
#if defined(ZEXT_FEATURE_MESSAGE_CATALOG) && ZEXT_FEATURE_MESSAGE_CATALOG == 1
  return zext_message_catalog_move(this_);
#else
  return (struct zext_moved_message_catalog_t *)(void *)this_;
#endif
}
static inline void
zext_internal_generic_message_catalog_drop(struct zext_moved_message_catalog_t *this_) {
#if defined(ZEXT_FEATURE_MESSAGE_CATALOG) && ZEXT_FEATURE_MESSAGE_CATALOG == 1
  zext_message_catalog_drop(this_);
#else
  (void)this_;
#endif
}

/* instance keyer: instance-key */
static inline const struct zext_loaned_instance_keyer_t *
zext_internal_generic_instance_keyer_loan(const struct zext_owned_instance_keyer_t *this_) {
#if defined(ZEXT_FEATURE_INSTANCE_KEY) && ZEXT_FEATURE_INSTANCE_KEY == 1
  return zext_instance_keyer_loan(this_);
#else
  return (const struct zext_loaned_instance_keyer_t *)(const void *)this_;
#endif
}
static inline struct zext_loaned_instance_keyer_t *
zext_internal_generic_instance_keyer_loan_mut(struct zext_owned_instance_keyer_t *this_) {
#if defined(ZEXT_FEATURE_INSTANCE_KEY) && ZEXT_FEATURE_INSTANCE_KEY == 1
  return zext_instance_keyer_loan_mut(this_);
#else
  return (struct zext_loaned_instance_keyer_t *)(void *)this_;
#endif
}
static inline struct zext_moved_instance_keyer_t *
zext_internal_generic_instance_keyer_move(struct zext_owned_instance_keyer_t *this_) {
#if defined(ZEXT_FEATURE_INSTANCE_KEY) && ZEXT_FEATURE_INSTANCE_KEY == 1
  return zext_instance_keyer_move(this_);
#else
  return (struct zext_moved_instance_keyer_t *)(void *)this_;
#endif
}
static inline void
zext_internal_generic_instance_keyer_drop(struct zext_moved_instance_keyer_t *this_) {
#if defined(ZEXT_FEATURE_INSTANCE_KEY) && ZEXT_FEATURE_INSTANCE_KEY == 1
  zext_instance_keyer_drop(this_);
#else
  (void)this_;
#endif
}

/* payload schema: message-payload */
static inline const struct zext_loaned_payload_schema_t *
zext_internal_generic_payload_schema_loan(const struct zext_owned_payload_schema_t *this_) {
#if defined(ZEXT_FEATURE_MESSAGE_PAYLOAD) && ZEXT_FEATURE_MESSAGE_PAYLOAD == 1
  return zext_payload_schema_loan(this_);
#else
  return (const struct zext_loaned_payload_schema_t *)(const void *)this_;
#endif
}
static inline struct zext_moved_payload_schema_t *
zext_internal_generic_payload_schema_move(struct zext_owned_payload_schema_t *this_) {
#if defined(ZEXT_FEATURE_MESSAGE_PAYLOAD) && ZEXT_FEATURE_MESSAGE_PAYLOAD == 1
  return zext_payload_schema_move(this_);
#else
  return (struct zext_moved_payload_schema_t *)(void *)this_;
#endif
}
static inline void
zext_internal_generic_payload_schema_drop(struct zext_moved_payload_schema_t *this_) {
#if defined(ZEXT_FEATURE_MESSAGE_PAYLOAD) && ZEXT_FEATURE_MESSAGE_PAYLOAD == 1
  zext_payload_schema_drop(this_);
#else
  (void)this_;
#endif
}

/* message payload: message-payload */
static inline const struct zext_loaned_message_payload_t *
zext_internal_generic_message_payload_loan(const struct zext_owned_message_payload_t *this_) {
#if defined(ZEXT_FEATURE_MESSAGE_PAYLOAD) && ZEXT_FEATURE_MESSAGE_PAYLOAD == 1
  return zext_message_payload_loan(this_);
#else
  return (const struct zext_loaned_message_payload_t *)(const void *)this_;
#endif
}
static inline struct zext_loaned_message_payload_t *
zext_internal_generic_message_payload_loan_mut(struct zext_owned_message_payload_t *this_) {
#if defined(ZEXT_FEATURE_MESSAGE_PAYLOAD) && ZEXT_FEATURE_MESSAGE_PAYLOAD == 1
  return zext_message_payload_loan_mut(this_);
#else
  return (struct zext_loaned_message_payload_t *)(void *)this_;
#endif
}
static inline struct zext_moved_message_payload_t *
zext_internal_generic_message_payload_move(struct zext_owned_message_payload_t *this_) {
#if defined(ZEXT_FEATURE_MESSAGE_PAYLOAD) && ZEXT_FEATURE_MESSAGE_PAYLOAD == 1
  return zext_message_payload_move(this_);
#else
  return (struct zext_moved_message_payload_t *)(void *)this_;
#endif
}
static inline void
zext_internal_generic_message_payload_drop(struct zext_moved_message_payload_t *this_) {
#if defined(ZEXT_FEATURE_MESSAGE_PAYLOAD) && ZEXT_FEATURE_MESSAGE_PAYLOAD == 1
  zext_message_payload_drop(this_);
#else
  (void)this_;
#endif
}

#endif /* __cplusplus, C11 */

#if defined(__cplusplus)

inline const struct zext_loaned_transport_t *zext_loan(
    const struct zext_owned_transport_t &x) {
  return zext_internal_generic_transport_loan(&x);
}
inline struct zext_moved_transport_t *zext_move(
    struct zext_owned_transport_t &x) {
  return zext_internal_generic_transport_move(&x);
}
inline void zext_drop(struct zext_moved_transport_t *x) {
  zext_internal_generic_transport_drop(x);
}
inline const struct zext_loaned_segment_sender_t *zext_loan(
    const struct zext_owned_segment_sender_t &x) {
  return zext_internal_generic_segment_sender_loan(&x);
}
inline struct zext_loaned_segment_sender_t *zext_loan_mut(
    struct zext_owned_segment_sender_t &x) {
  return zext_internal_generic_segment_sender_loan_mut(&x);
}
inline struct zext_moved_segment_sender_t *zext_move(
    struct zext_owned_segment_sender_t &x) {
  return zext_internal_generic_segment_sender_move(&x);
}
inline void zext_drop(struct zext_moved_segment_sender_t *x) {
  zext_internal_generic_segment_sender_drop(x);
}
inline const struct zext_loaned_channel_sample_t *zext_loan(
    const struct zext_owned_channel_sample_t &x) {
  return zext_internal_generic_channel_sample_loan(&x);
}
inline struct zext_moved_channel_sample_t *zext_move(
    struct zext_owned_channel_sample_t &x) {
  return zext_internal_generic_channel_sample_move(&x);
}
inline void zext_drop(struct zext_moved_channel_sample_t *x) {
  zext_internal_generic_channel_sample_drop(x);
}
inline const struct zext_loaned_channel_query_t *zext_loan(
    const struct zext_owned_channel_query_t &x) {
  return zext_internal_generic_channel_query_loan(&x);
}
inline struct zext_moved_channel_query_t *zext_move(
    struct zext_owned_channel_query_t &x) {
  return zext_internal_generic_channel_query_move(&x);
}
inline void zext_drop(struct zext_moved_channel_query_t *x) {
  zext_internal_generic_channel_query_drop(x);
}
inline const struct zext_loaned_channel_reply_t *zext_loan(
    const struct zext_owned_channel_reply_t &x) {
  return zext_internal_generic_channel_reply_loan(&x);
}
inline struct zext_moved_channel_reply_t *zext_move(
    struct zext_owned_channel_reply_t &x) {
  return zext_internal_generic_channel_reply_move(&x);
}
inline void zext_drop(struct zext_moved_channel_reply_t *x) {
  zext_internal_generic_channel_reply_drop(x);
}
inline const struct zext_loaned_time_base_t *zext_loan(
    const struct zext_owned_time_base_t &x) {
  return zext_internal_generic_time_base_loan(&x);
}
inline struct zext_moved_time_base_t *zext_move(
    struct zext_owned_time_base_t &x) {
  return zext_internal_generic_time_base_move(&x);
}
inline void zext_drop(struct zext_moved_time_base_t *x) {
  zext_internal_generic_time_base_drop(x);
}
inline const struct zext_loaned_entropy_t *zext_loan(
    const struct zext_owned_entropy_t &x) {
  return zext_internal_generic_entropy_loan(&x);
}
inline struct zext_moved_entropy_t *zext_move(
    struct zext_owned_entropy_t &x) {
  return zext_internal_generic_entropy_move(&x);
}
inline void zext_drop(struct zext_moved_entropy_t *x) {
  zext_internal_generic_entropy_drop(x);
}
inline const struct zext_loaned_closure_supervision_t *zext_loan(
    const struct zext_owned_closure_supervision_t &x) {
  return zext_internal_generic_closure_supervision_loan(&x);
}
inline struct zext_moved_closure_supervision_t *zext_move(
    struct zext_owned_closure_supervision_t &x) {
  return zext_internal_generic_closure_supervision_move(&x);
}
inline void zext_drop(struct zext_moved_closure_supervision_t *x) {
  zext_internal_generic_closure_supervision_drop(x);
}
inline const struct zext_loaned_closure_declaration_event_t *zext_loan(
    const struct zext_owned_closure_declaration_event_t &x) {
  return zext_internal_generic_closure_declaration_event_loan(&x);
}
inline struct zext_moved_closure_declaration_event_t *zext_move(
    struct zext_owned_closure_declaration_event_t &x) {
  return zext_internal_generic_closure_declaration_event_move(&x);
}
inline void zext_drop(struct zext_moved_closure_declaration_event_t *x) {
  zext_internal_generic_closure_declaration_event_drop(x);
}
inline const struct zext_loaned_declaration_listener_t *zext_loan(
    const struct zext_owned_declaration_listener_t &x) {
  return zext_internal_generic_declaration_listener_loan(&x);
}
inline struct zext_moved_declaration_listener_t *zext_move(
    struct zext_owned_declaration_listener_t &x) {
  return zext_internal_generic_declaration_listener_move(&x);
}
inline void zext_drop(struct zext_moved_declaration_listener_t *x) {
  zext_internal_generic_declaration_listener_drop(x);
}
inline const struct zext_loaned_closure_link_event_with_cause_t *zext_loan(
    const struct zext_owned_closure_link_event_with_cause_t &x) {
  return zext_internal_generic_closure_link_event_with_cause_loan(&x);
}
inline struct zext_moved_closure_link_event_with_cause_t *zext_move(
    struct zext_owned_closure_link_event_with_cause_t &x) {
  return zext_internal_generic_closure_link_event_with_cause_move(&x);
}
inline void zext_drop(struct zext_moved_closure_link_event_with_cause_t *x) {
  zext_internal_generic_closure_link_event_with_cause_drop(x);
}
inline const struct zext_loaned_link_event_with_cause_t *zext_loan(
    const struct zext_owned_link_event_with_cause_t &x) {
  return zext_internal_generic_link_event_with_cause_loan(&x);
}
inline struct zext_moved_link_event_with_cause_t *zext_move(
    struct zext_owned_link_event_with_cause_t &x) {
  return zext_internal_generic_link_event_with_cause_move(&x);
}
inline void zext_drop(struct zext_moved_link_event_with_cause_t *x) {
  zext_internal_generic_link_event_with_cause_drop(x);
}
inline const struct zext_loaned_e2e_sender_t *zext_loan(
    const struct zext_owned_e2e_sender_t &x) {
  return zext_internal_generic_e2e_sender_loan(&x);
}
inline struct zext_loaned_e2e_sender_t *zext_loan_mut(
    struct zext_owned_e2e_sender_t &x) {
  return zext_internal_generic_e2e_sender_loan_mut(&x);
}
inline struct zext_moved_e2e_sender_t *zext_move(
    struct zext_owned_e2e_sender_t &x) {
  return zext_internal_generic_e2e_sender_move(&x);
}
inline void zext_drop(struct zext_moved_e2e_sender_t *x) {
  zext_internal_generic_e2e_sender_drop(x);
}
inline const struct zext_loaned_e2e_receiver_t *zext_loan(
    const struct zext_owned_e2e_receiver_t &x) {
  return zext_internal_generic_e2e_receiver_loan(&x);
}
inline struct zext_moved_e2e_receiver_t *zext_move(
    struct zext_owned_e2e_receiver_t &x) {
  return zext_internal_generic_e2e_receiver_move(&x);
}
inline void zext_drop(struct zext_moved_e2e_receiver_t *x) {
  zext_internal_generic_e2e_receiver_drop(x);
}
inline const struct zext_loaned_stream_supervisor_t *zext_loan(
    const struct zext_owned_stream_supervisor_t &x) {
  return zext_internal_generic_stream_supervisor_loan(&x);
}
inline struct zext_loaned_stream_supervisor_t *zext_loan_mut(
    struct zext_owned_stream_supervisor_t &x) {
  return zext_internal_generic_stream_supervisor_loan_mut(&x);
}
inline struct zext_moved_stream_supervisor_t *zext_move(
    struct zext_owned_stream_supervisor_t &x) {
  return zext_internal_generic_stream_supervisor_move(&x);
}
inline void zext_drop(struct zext_moved_stream_supervisor_t *x) {
  zext_internal_generic_stream_supervisor_drop(x);
}
inline const struct zext_loaned_closure_stream_loss_t *zext_loan(
    const struct zext_owned_closure_stream_loss_t &x) {
  return zext_internal_generic_closure_stream_loss_loan(&x);
}
inline struct zext_moved_closure_stream_loss_t *zext_move(
    struct zext_owned_closure_stream_loss_t &x) {
  return zext_internal_generic_closure_stream_loss_move(&x);
}
inline void zext_drop(struct zext_moved_closure_stream_loss_t *x) {
  zext_internal_generic_closure_stream_loss_drop(x);
}
inline const struct zext_loaned_replay_publisher_t *zext_loan(
    const struct zext_owned_replay_publisher_t &x) {
  return zext_internal_generic_replay_publisher_loan(&x);
}
inline struct zext_moved_replay_publisher_t *zext_move(
    struct zext_owned_replay_publisher_t &x) {
  return zext_internal_generic_replay_publisher_move(&x);
}
inline void zext_drop(struct zext_moved_replay_publisher_t *x) {
  zext_internal_generic_replay_publisher_drop(x);
}
inline const struct zext_loaned_replay_subscriber_t *zext_loan(
    const struct zext_owned_replay_subscriber_t &x) {
  return zext_internal_generic_replay_subscriber_loan(&x);
}
inline struct zext_moved_replay_subscriber_t *zext_move(
    struct zext_owned_replay_subscriber_t &x) {
  return zext_internal_generic_replay_subscriber_move(&x);
}
inline void zext_drop(struct zext_moved_replay_subscriber_t *x) {
  zext_internal_generic_replay_subscriber_drop(x);
}
inline const struct zext_loaned_closure_replay_sample_t *zext_loan(
    const struct zext_owned_closure_replay_sample_t &x) {
  return zext_internal_generic_closure_replay_sample_loan(&x);
}
inline struct zext_moved_closure_replay_sample_t *zext_move(
    struct zext_owned_closure_replay_sample_t &x) {
  return zext_internal_generic_closure_replay_sample_move(&x);
}
inline void zext_drop(struct zext_moved_closure_replay_sample_t *x) {
  zext_internal_generic_closure_replay_sample_drop(x);
}
inline const struct zext_loaned_transfer_receiver_t *zext_loan(
    const struct zext_owned_transfer_receiver_t &x) {
  return zext_internal_generic_transfer_receiver_loan(&x);
}
inline struct zext_loaned_transfer_receiver_t *zext_loan_mut(
    struct zext_owned_transfer_receiver_t &x) {
  return zext_internal_generic_transfer_receiver_loan_mut(&x);
}
inline struct zext_moved_transfer_receiver_t *zext_move(
    struct zext_owned_transfer_receiver_t &x) {
  return zext_internal_generic_transfer_receiver_move(&x);
}
inline void zext_drop(struct zext_moved_transfer_receiver_t *x) {
  zext_internal_generic_transfer_receiver_drop(x);
}
inline const struct zext_loaned_transfer_sender_t *zext_loan(
    const struct zext_owned_transfer_sender_t &x) {
  return zext_internal_generic_transfer_sender_loan(&x);
}
inline struct zext_loaned_transfer_sender_t *zext_loan_mut(
    struct zext_owned_transfer_sender_t &x) {
  return zext_internal_generic_transfer_sender_loan_mut(&x);
}
inline struct zext_moved_transfer_sender_t *zext_move(
    struct zext_owned_transfer_sender_t &x) {
  return zext_internal_generic_transfer_sender_move(&x);
}
inline void zext_drop(struct zext_moved_transfer_sender_t *x) {
  zext_internal_generic_transfer_sender_drop(x);
}
inline const struct zext_loaned_transfer_endpoint_t *zext_loan(
    const struct zext_owned_transfer_endpoint_t &x) {
  return zext_internal_generic_transfer_endpoint_loan(&x);
}
inline struct zext_moved_transfer_endpoint_t *zext_move(
    struct zext_owned_transfer_endpoint_t &x) {
  return zext_internal_generic_transfer_endpoint_move(&x);
}
inline void zext_drop(struct zext_moved_transfer_endpoint_t *x) {
  zext_internal_generic_transfer_endpoint_drop(x);
}
inline const struct zext_loaned_closure_transfer_t *zext_loan(
    const struct zext_owned_closure_transfer_t &x) {
  return zext_internal_generic_closure_transfer_loan(&x);
}
inline struct zext_moved_closure_transfer_t *zext_move(
    struct zext_owned_closure_transfer_t &x) {
  return zext_internal_generic_closure_transfer_move(&x);
}
inline void zext_drop(struct zext_moved_closure_transfer_t *x) {
  zext_internal_generic_closure_transfer_drop(x);
}
inline const struct zext_loaned_message_catalog_t *zext_loan(
    const struct zext_owned_message_catalog_t &x) {
  return zext_internal_generic_message_catalog_loan(&x);
}
inline struct zext_moved_message_catalog_t *zext_move(
    struct zext_owned_message_catalog_t &x) {
  return zext_internal_generic_message_catalog_move(&x);
}
inline void zext_drop(struct zext_moved_message_catalog_t *x) {
  zext_internal_generic_message_catalog_drop(x);
}
inline const struct zext_loaned_instance_keyer_t *zext_loan(
    const struct zext_owned_instance_keyer_t &x) {
  return zext_internal_generic_instance_keyer_loan(&x);
}
inline struct zext_loaned_instance_keyer_t *zext_loan_mut(
    struct zext_owned_instance_keyer_t &x) {
  return zext_internal_generic_instance_keyer_loan_mut(&x);
}
inline struct zext_moved_instance_keyer_t *zext_move(
    struct zext_owned_instance_keyer_t &x) {
  return zext_internal_generic_instance_keyer_move(&x);
}
inline void zext_drop(struct zext_moved_instance_keyer_t *x) {
  zext_internal_generic_instance_keyer_drop(x);
}
inline const struct zext_loaned_payload_schema_t *zext_loan(
    const struct zext_owned_payload_schema_t &x) {
  return zext_internal_generic_payload_schema_loan(&x);
}
inline struct zext_moved_payload_schema_t *zext_move(
    struct zext_owned_payload_schema_t &x) {
  return zext_internal_generic_payload_schema_move(&x);
}
inline void zext_drop(struct zext_moved_payload_schema_t *x) {
  zext_internal_generic_payload_schema_drop(x);
}
inline const struct zext_loaned_message_payload_t *zext_loan(
    const struct zext_owned_message_payload_t &x) {
  return zext_internal_generic_message_payload_loan(&x);
}
inline struct zext_loaned_message_payload_t *zext_loan_mut(
    struct zext_owned_message_payload_t &x) {
  return zext_internal_generic_message_payload_loan_mut(&x);
}
inline struct zext_moved_message_payload_t *zext_move(
    struct zext_owned_message_payload_t &x) {
  return zext_internal_generic_message_payload_move(&x);
}
inline void zext_drop(struct zext_moved_message_payload_t *x) {
  zext_internal_generic_message_payload_drop(x);
}

#elif defined(__STDC_VERSION__) && __STDC_VERSION__ >= 201112L

/* The generic handle macros in C11 (the section above): each _Generic list
 * names the forwarder of every handle, chosen by the handle's type. */
#define zext_loan(x) \
  _Generic(&(x), \
      struct zext_owned_transport_t *: zext_internal_generic_transport_loan, \
      const struct zext_owned_transport_t *: zext_internal_generic_transport_loan, \
      struct zext_owned_segment_sender_t *: zext_internal_generic_segment_sender_loan, \
      const struct zext_owned_segment_sender_t *: zext_internal_generic_segment_sender_loan, \
      struct zext_owned_channel_sample_t *: zext_internal_generic_channel_sample_loan, \
      const struct zext_owned_channel_sample_t *: zext_internal_generic_channel_sample_loan, \
      struct zext_owned_channel_query_t *: zext_internal_generic_channel_query_loan, \
      const struct zext_owned_channel_query_t *: zext_internal_generic_channel_query_loan, \
      struct zext_owned_channel_reply_t *: zext_internal_generic_channel_reply_loan, \
      const struct zext_owned_channel_reply_t *: zext_internal_generic_channel_reply_loan, \
      struct zext_owned_time_base_t *: zext_internal_generic_time_base_loan, \
      const struct zext_owned_time_base_t *: zext_internal_generic_time_base_loan, \
      struct zext_owned_entropy_t *: zext_internal_generic_entropy_loan, \
      const struct zext_owned_entropy_t *: zext_internal_generic_entropy_loan, \
      struct zext_owned_closure_supervision_t *: zext_internal_generic_closure_supervision_loan, \
      const struct zext_owned_closure_supervision_t *: zext_internal_generic_closure_supervision_loan, \
      struct zext_owned_closure_declaration_event_t *: zext_internal_generic_closure_declaration_event_loan, \
      const struct zext_owned_closure_declaration_event_t *: zext_internal_generic_closure_declaration_event_loan, \
      struct zext_owned_declaration_listener_t *: zext_internal_generic_declaration_listener_loan, \
      const struct zext_owned_declaration_listener_t *: zext_internal_generic_declaration_listener_loan, \
      struct zext_owned_closure_link_event_with_cause_t *: zext_internal_generic_closure_link_event_with_cause_loan, \
      const struct zext_owned_closure_link_event_with_cause_t *: zext_internal_generic_closure_link_event_with_cause_loan, \
      struct zext_owned_link_event_with_cause_t *: zext_internal_generic_link_event_with_cause_loan, \
      const struct zext_owned_link_event_with_cause_t *: zext_internal_generic_link_event_with_cause_loan, \
      struct zext_owned_e2e_sender_t *: zext_internal_generic_e2e_sender_loan, \
      const struct zext_owned_e2e_sender_t *: zext_internal_generic_e2e_sender_loan, \
      struct zext_owned_e2e_receiver_t *: zext_internal_generic_e2e_receiver_loan, \
      const struct zext_owned_e2e_receiver_t *: zext_internal_generic_e2e_receiver_loan, \
      struct zext_owned_stream_supervisor_t *: zext_internal_generic_stream_supervisor_loan, \
      const struct zext_owned_stream_supervisor_t *: zext_internal_generic_stream_supervisor_loan, \
      struct zext_owned_closure_stream_loss_t *: zext_internal_generic_closure_stream_loss_loan, \
      const struct zext_owned_closure_stream_loss_t *: zext_internal_generic_closure_stream_loss_loan, \
      struct zext_owned_replay_publisher_t *: zext_internal_generic_replay_publisher_loan, \
      const struct zext_owned_replay_publisher_t *: zext_internal_generic_replay_publisher_loan, \
      struct zext_owned_replay_subscriber_t *: zext_internal_generic_replay_subscriber_loan, \
      const struct zext_owned_replay_subscriber_t *: zext_internal_generic_replay_subscriber_loan, \
      struct zext_owned_closure_replay_sample_t *: zext_internal_generic_closure_replay_sample_loan, \
      const struct zext_owned_closure_replay_sample_t *: zext_internal_generic_closure_replay_sample_loan, \
      struct zext_owned_transfer_receiver_t *: zext_internal_generic_transfer_receiver_loan, \
      const struct zext_owned_transfer_receiver_t *: zext_internal_generic_transfer_receiver_loan, \
      struct zext_owned_transfer_sender_t *: zext_internal_generic_transfer_sender_loan, \
      const struct zext_owned_transfer_sender_t *: zext_internal_generic_transfer_sender_loan, \
      struct zext_owned_transfer_endpoint_t *: zext_internal_generic_transfer_endpoint_loan, \
      const struct zext_owned_transfer_endpoint_t *: zext_internal_generic_transfer_endpoint_loan, \
      struct zext_owned_closure_transfer_t *: zext_internal_generic_closure_transfer_loan, \
      const struct zext_owned_closure_transfer_t *: zext_internal_generic_closure_transfer_loan, \
      struct zext_owned_message_catalog_t *: zext_internal_generic_message_catalog_loan, \
      const struct zext_owned_message_catalog_t *: zext_internal_generic_message_catalog_loan, \
      struct zext_owned_instance_keyer_t *: zext_internal_generic_instance_keyer_loan, \
      const struct zext_owned_instance_keyer_t *: zext_internal_generic_instance_keyer_loan, \
      struct zext_owned_payload_schema_t *: zext_internal_generic_payload_schema_loan, \
      const struct zext_owned_payload_schema_t *: zext_internal_generic_payload_schema_loan, \
      struct zext_owned_message_payload_t *: zext_internal_generic_message_payload_loan, \
      const struct zext_owned_message_payload_t *: zext_internal_generic_message_payload_loan) \
  (&(x))
#define zext_loan_mut(x) \
  _Generic(&(x), \
      struct zext_owned_segment_sender_t *: zext_internal_generic_segment_sender_loan_mut, \
      struct zext_owned_e2e_sender_t *: zext_internal_generic_e2e_sender_loan_mut, \
      struct zext_owned_stream_supervisor_t *: zext_internal_generic_stream_supervisor_loan_mut, \
      struct zext_owned_transfer_receiver_t *: zext_internal_generic_transfer_receiver_loan_mut, \
      struct zext_owned_transfer_sender_t *: zext_internal_generic_transfer_sender_loan_mut, \
      struct zext_owned_instance_keyer_t *: zext_internal_generic_instance_keyer_loan_mut, \
      struct zext_owned_message_payload_t *: zext_internal_generic_message_payload_loan_mut) \
  (&(x))
#define zext_move(x) \
  _Generic(&(x), \
      struct zext_owned_transport_t *: zext_internal_generic_transport_move, \
      struct zext_owned_segment_sender_t *: zext_internal_generic_segment_sender_move, \
      struct zext_owned_channel_sample_t *: zext_internal_generic_channel_sample_move, \
      struct zext_owned_channel_query_t *: zext_internal_generic_channel_query_move, \
      struct zext_owned_channel_reply_t *: zext_internal_generic_channel_reply_move, \
      struct zext_owned_time_base_t *: zext_internal_generic_time_base_move, \
      struct zext_owned_entropy_t *: zext_internal_generic_entropy_move, \
      struct zext_owned_closure_supervision_t *: zext_internal_generic_closure_supervision_move, \
      struct zext_owned_closure_declaration_event_t *: zext_internal_generic_closure_declaration_event_move, \
      struct zext_owned_declaration_listener_t *: zext_internal_generic_declaration_listener_move, \
      struct zext_owned_closure_link_event_with_cause_t *: zext_internal_generic_closure_link_event_with_cause_move, \
      struct zext_owned_link_event_with_cause_t *: zext_internal_generic_link_event_with_cause_move, \
      struct zext_owned_e2e_sender_t *: zext_internal_generic_e2e_sender_move, \
      struct zext_owned_e2e_receiver_t *: zext_internal_generic_e2e_receiver_move, \
      struct zext_owned_stream_supervisor_t *: zext_internal_generic_stream_supervisor_move, \
      struct zext_owned_closure_stream_loss_t *: zext_internal_generic_closure_stream_loss_move, \
      struct zext_owned_replay_publisher_t *: zext_internal_generic_replay_publisher_move, \
      struct zext_owned_replay_subscriber_t *: zext_internal_generic_replay_subscriber_move, \
      struct zext_owned_closure_replay_sample_t *: zext_internal_generic_closure_replay_sample_move, \
      struct zext_owned_transfer_receiver_t *: zext_internal_generic_transfer_receiver_move, \
      struct zext_owned_transfer_sender_t *: zext_internal_generic_transfer_sender_move, \
      struct zext_owned_transfer_endpoint_t *: zext_internal_generic_transfer_endpoint_move, \
      struct zext_owned_closure_transfer_t *: zext_internal_generic_closure_transfer_move, \
      struct zext_owned_message_catalog_t *: zext_internal_generic_message_catalog_move, \
      struct zext_owned_instance_keyer_t *: zext_internal_generic_instance_keyer_move, \
      struct zext_owned_payload_schema_t *: zext_internal_generic_payload_schema_move, \
      struct zext_owned_message_payload_t *: zext_internal_generic_message_payload_move) \
  (&(x))
#define zext_drop(x) \
  _Generic((x), \
      struct zext_moved_transport_t *: zext_internal_generic_transport_drop, \
      struct zext_moved_segment_sender_t *: zext_internal_generic_segment_sender_drop, \
      struct zext_moved_channel_sample_t *: zext_internal_generic_channel_sample_drop, \
      struct zext_moved_channel_query_t *: zext_internal_generic_channel_query_drop, \
      struct zext_moved_channel_reply_t *: zext_internal_generic_channel_reply_drop, \
      struct zext_moved_time_base_t *: zext_internal_generic_time_base_drop, \
      struct zext_moved_entropy_t *: zext_internal_generic_entropy_drop, \
      struct zext_moved_closure_supervision_t *: zext_internal_generic_closure_supervision_drop, \
      struct zext_moved_closure_declaration_event_t *: zext_internal_generic_closure_declaration_event_drop, \
      struct zext_moved_declaration_listener_t *: zext_internal_generic_declaration_listener_drop, \
      struct zext_moved_closure_link_event_with_cause_t *: zext_internal_generic_closure_link_event_with_cause_drop, \
      struct zext_moved_link_event_with_cause_t *: zext_internal_generic_link_event_with_cause_drop, \
      struct zext_moved_e2e_sender_t *: zext_internal_generic_e2e_sender_drop, \
      struct zext_moved_e2e_receiver_t *: zext_internal_generic_e2e_receiver_drop, \
      struct zext_moved_stream_supervisor_t *: zext_internal_generic_stream_supervisor_drop, \
      struct zext_moved_closure_stream_loss_t *: zext_internal_generic_closure_stream_loss_drop, \
      struct zext_moved_replay_publisher_t *: zext_internal_generic_replay_publisher_drop, \
      struct zext_moved_replay_subscriber_t *: zext_internal_generic_replay_subscriber_drop, \
      struct zext_moved_closure_replay_sample_t *: zext_internal_generic_closure_replay_sample_drop, \
      struct zext_moved_transfer_receiver_t *: zext_internal_generic_transfer_receiver_drop, \
      struct zext_moved_transfer_sender_t *: zext_internal_generic_transfer_sender_drop, \
      struct zext_moved_transfer_endpoint_t *: zext_internal_generic_transfer_endpoint_drop, \
      struct zext_moved_closure_transfer_t *: zext_internal_generic_closure_transfer_drop, \
      struct zext_moved_message_catalog_t *: zext_internal_generic_message_catalog_drop, \
      struct zext_moved_instance_keyer_t *: zext_internal_generic_instance_keyer_drop, \
      struct zext_moved_payload_schema_t *: zext_internal_generic_payload_schema_drop, \
      struct zext_moved_message_payload_t *: zext_internal_generic_message_payload_drop) \
  (x)

#endif /* __cplusplus, C11 */

#endif /* INCLUDE_ZEXT_HANDLES_H */
