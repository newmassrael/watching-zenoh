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
 * This section states how the cooperative engine calls a program's
 * subscriber and queryable callbacks. A callback is called as zenoh-pico calls it: with no lock of
 * the library held, on the thread that delivers (the read task, or the thread
 * whose zp_read or put reached it), so it may run on two threads at once and
 * may be called again from inside itself:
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
 * The library lets go of a callback once, after its last call has returned:
 * then its drop runs, and z_undeclare_subscriber returns after it, as
 * zenoh-pico's undeclare does.
 *
 * A library built without std has no thread-local storage to mark a thread
 * inside a callback with, so it marks each in a table of CALLBACK_THREADS
 * entries in the multi-threaded arm and of one in the single-threaded arm,
 * where the program calls from one thread at a time. A callback a thread past
 * the table would run is not run, and is counted here. */

/* How many callbacks the library did not run because the threads already
 * inside callbacks filled its table; 0 in a library with std, which runs
 * every one. */
#if defined(WZ_FEATURE_CALLBACKS_REFUSED) && WZ_FEATURE_CALLBACKS_REFUSED == 1
ZEXT_API size_t ZEXT_CALL zext_callbacks_get_refused(void);
#endif

typedef size_t (ZEXT_CALL *zext_pfn_callbacks_get_refused_t)(void);

/* ================================================ closures
 *
 * A callback the library calls again and again is a closure: the call, the
 * program's context, and a drop that runs once, with the context, when the
 * library lets the closure go. zext_closure_<event>(&c, call, drop, context)
 * builds one; the door that takes it takes zext_closure_<event>_move(&c),
 * after which the library owns it. A closure the program keeps is ended with
 * zext_closure_<event>_drop, which runs its drop at most once. call is
 * required for the closure to be called; drop and context may be NULL.
 *
 * The call takes the event first and the context last, as zenoh-pico's
 * closures do (`vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
 * `z_result_t z_closure_sample(z_owned_closure_sample_t *closure,`),
 * and the closure has zenoh-pico's owned, loaned and moved forms
 * (`vendor/zenoh-pico/include/zenoh-pico/api/types.h` @
 * `_Z_OWNED_TYPE_VALUE(_z_closure_sample_t, closure_sample)`). The event is
 * lent for the call only: a program that keeps any of it copies it.
 *
 * zext_closure_<event> answers Z_OK, or ZEXT_ERR_NULL for a NULL closure;
 * it does not call drop on failure. Every closure type is declared in every
 * build; its doors are present in a build with the capability of the door
 * that takes it. The event types are declared by the header of that door. */

struct zext_declaration_event_t;
struct zext_loaned_link_event_with_cause_t;
struct zext_supervision_expiry_t;
struct zext_stream_loss_t;
struct zext_replay_sample_t;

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

/* remote-declaration-watch or declarations-synced-event */
#if (defined(WZ_FEATURE_REMOTE_DECLARATION_WATCH) && \
     WZ_FEATURE_REMOTE_DECLARATION_WATCH == 1) || \
    (defined(WZ_FEATURE_DECLARATIONS_SYNCED_EVENT) && \
     WZ_FEATURE_DECLARATIONS_SYNCED_EVENT == 1)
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
    defined(WZ_FEATURE_LINK_EVENT_CAUSE) && WZ_FEATURE_LINK_EVENT_CAUSE == 1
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
#if defined(WZ_FEATURE_SUPERVISION) && WZ_FEATURE_SUPERVISION == 1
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
#if defined(WZ_FEATURE_E2E_SUPERVISION) && WZ_FEATURE_E2E_SUPERVISION == 1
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
#if defined(WZ_FEATURE_REPLAY_CACHE) && WZ_FEATURE_REPLAY_CACHE == 1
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

/* ================================================ the time base
 *
 * The one source of monotonic time the library reads (zext/node.h holds its
 * doors). A reading the library keeps in 32-bit milliseconds is derived from
 * it by the library; the program supplies nanoseconds only.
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

typedef struct zext_owned_time_base_t {
  void *_handle;
} zext_owned_time_base_t;
typedef struct zext_loaned_time_base_t {
  void *_handle;
} zext_loaned_time_base_t;
typedef struct zext_moved_time_base_t {
  zext_owned_time_base_t _this;
} zext_moved_time_base_t;

#ifdef __cplusplus
}
#endif

/* ================================================ generic handle macros
 *
 * zext_loan(x) lends an owned handle x, zext_move(x) moves it, and
 * zext_drop(m) ends the moved handle m, choosing the door by the handle's
 * type, as zenoh-pico's z_loan / z_move / z_drop do
 * (`vendor/zenoh-pico/include/zenoh-pico/api/macros.h` @
 * `#define z_loan(x) _Generic((x),`): with C11 _Generic in C, and with
 * overloads in C++
 * (`vendor/zenoh-pico/include/zenoh-pico/api/macros.h` @
 * `inline const z_loaned_keyexpr_t* z_loan(const z_owned_keyexpr_t& x)`).
 * A handle is named here in a build with its capability. zext_loan_mut names
 * the handles that lend a mutable form, and no handle does yet: a program
 * that passes it any handle does not compile. A C99 program has no _Generic
 * and calls the handle's own doors.
 *
 * The C++ overloads are defined here, where a domain header has not been
 * read yet, so each handle's doors are declared again by struct tag; a
 * declaration that disagrees with its domain header's does not compile as
 * C++. A handle added to a domain header is added to every list below. */

#if defined(__cplusplus)

/* app-transport */
#if defined(WZ_FEATURE_APP_TRANSPORT) && WZ_FEATURE_APP_TRANSPORT == 1
extern "C" {
ZEXT_API const struct zext_loaned_transport_t *ZEXT_CALL
zext_transport_loan(const struct zext_owned_transport_t *this_);
ZEXT_API struct zext_moved_transport_t *ZEXT_CALL
zext_transport_move(struct zext_owned_transport_t *this_);
ZEXT_API void ZEXT_CALL
zext_transport_drop(struct zext_moved_transport_t *this_);
}
inline const struct zext_loaned_transport_t *zext_loan(
    const struct zext_owned_transport_t &x) {
  return zext_transport_loan(&x);
}
inline struct zext_moved_transport_t *zext_move(
    struct zext_owned_transport_t &x) {
  return zext_transport_move(&x);
}
inline void zext_drop(struct zext_moved_transport_t *x) {
  zext_transport_drop(x);
}
#endif

/* segment-sender */
#if defined(WZ_FEATURE_SEGMENT_SENDER) && WZ_FEATURE_SEGMENT_SENDER == 1
extern "C" {
ZEXT_API const struct zext_loaned_segment_sender_t *ZEXT_CALL
zext_segment_sender_loan(const struct zext_owned_segment_sender_t *this_);
ZEXT_API struct zext_moved_segment_sender_t *ZEXT_CALL
zext_segment_sender_move(struct zext_owned_segment_sender_t *this_);
ZEXT_API void ZEXT_CALL
zext_segment_sender_drop(struct zext_moved_segment_sender_t *this_);
}
inline const struct zext_loaned_segment_sender_t *zext_loan(
    const struct zext_owned_segment_sender_t &x) {
  return zext_segment_sender_loan(&x);
}
inline struct zext_moved_segment_sender_t *zext_move(
    struct zext_owned_segment_sender_t &x) {
  return zext_segment_sender_move(&x);
}
inline void zext_drop(struct zext_moved_segment_sender_t *x) {
  zext_segment_sender_drop(x);
}
#endif

/* placed-channels */
#if defined(WZ_FEATURE_PLACED_CHANNELS) && WZ_FEATURE_PLACED_CHANNELS == 1
extern "C" {
ZEXT_API const struct zext_loaned_channel_sample_t *ZEXT_CALL
zext_channel_sample_loan(const struct zext_owned_channel_sample_t *this_);
ZEXT_API struct zext_moved_channel_sample_t *ZEXT_CALL
zext_channel_sample_move(struct zext_owned_channel_sample_t *this_);
ZEXT_API void ZEXT_CALL
zext_channel_sample_drop(struct zext_moved_channel_sample_t *this_);
}
inline const struct zext_loaned_channel_sample_t *zext_loan(
    const struct zext_owned_channel_sample_t &x) {
  return zext_channel_sample_loan(&x);
}
inline struct zext_moved_channel_sample_t *zext_move(
    struct zext_owned_channel_sample_t &x) {
  return zext_channel_sample_move(&x);
}
inline void zext_drop(struct zext_moved_channel_sample_t *x) {
  zext_channel_sample_drop(x);
}
#endif

/* placed-channels with Z_FEATURE_QUERYABLE */
#if defined(WZ_FEATURE_PLACED_CHANNELS) && WZ_FEATURE_PLACED_CHANNELS == 1 && \
    defined(Z_FEATURE_QUERYABLE) && Z_FEATURE_QUERYABLE == 1
extern "C" {
ZEXT_API const struct zext_loaned_channel_query_t *ZEXT_CALL
zext_channel_query_loan(const struct zext_owned_channel_query_t *this_);
ZEXT_API struct zext_moved_channel_query_t *ZEXT_CALL
zext_channel_query_move(struct zext_owned_channel_query_t *this_);
ZEXT_API void ZEXT_CALL
zext_channel_query_drop(struct zext_moved_channel_query_t *this_);
}
inline const struct zext_loaned_channel_query_t *zext_loan(
    const struct zext_owned_channel_query_t &x) {
  return zext_channel_query_loan(&x);
}
inline struct zext_moved_channel_query_t *zext_move(
    struct zext_owned_channel_query_t &x) {
  return zext_channel_query_move(&x);
}
inline void zext_drop(struct zext_moved_channel_query_t *x) {
  zext_channel_query_drop(x);
}
#endif

/* placed-channels with Z_FEATURE_QUERY */
#if defined(WZ_FEATURE_PLACED_CHANNELS) && WZ_FEATURE_PLACED_CHANNELS == 1 && \
    defined(Z_FEATURE_QUERY) && Z_FEATURE_QUERY == 1
extern "C" {
ZEXT_API const struct zext_loaned_channel_reply_t *ZEXT_CALL
zext_channel_reply_loan(const struct zext_owned_channel_reply_t *this_);
ZEXT_API struct zext_moved_channel_reply_t *ZEXT_CALL
zext_channel_reply_move(struct zext_owned_channel_reply_t *this_);
ZEXT_API void ZEXT_CALL
zext_channel_reply_drop(struct zext_moved_channel_reply_t *this_);
}
inline const struct zext_loaned_channel_reply_t *zext_loan(
    const struct zext_owned_channel_reply_t &x) {
  return zext_channel_reply_loan(&x);
}
inline struct zext_moved_channel_reply_t *zext_move(
    struct zext_owned_channel_reply_t &x) {
  return zext_channel_reply_move(&x);
}
inline void zext_drop(struct zext_moved_channel_reply_t *x) {
  zext_channel_reply_drop(x);
}
#endif

/* time-base */
#if defined(WZ_FEATURE_TIME_BASE) && WZ_FEATURE_TIME_BASE == 1
extern "C" {
ZEXT_API const struct zext_loaned_time_base_t *ZEXT_CALL
zext_time_base_loan(const struct zext_owned_time_base_t *this_);
ZEXT_API struct zext_moved_time_base_t *ZEXT_CALL
zext_time_base_move(struct zext_owned_time_base_t *this_);
ZEXT_API void ZEXT_CALL
zext_time_base_drop(struct zext_moved_time_base_t *this_);
}
inline const struct zext_loaned_time_base_t *zext_loan(
    const struct zext_owned_time_base_t &x) {
  return zext_time_base_loan(&x);
}
inline struct zext_moved_time_base_t *zext_move(
    struct zext_owned_time_base_t &x) {
  return zext_time_base_move(&x);
}
inline void zext_drop(struct zext_moved_time_base_t *x) {
  zext_time_base_drop(x);
}
#endif

/* supervision */
#if defined(WZ_FEATURE_SUPERVISION) && WZ_FEATURE_SUPERVISION == 1
inline const struct zext_loaned_closure_supervision_t *zext_loan(
    const struct zext_owned_closure_supervision_t &x) {
  return zext_closure_supervision_loan(&x);
}
inline struct zext_moved_closure_supervision_t *zext_move(
    struct zext_owned_closure_supervision_t &x) {
  return zext_closure_supervision_move(&x);
}
inline void zext_drop(struct zext_moved_closure_supervision_t *x) {
  zext_closure_supervision_drop(x);
}
#endif

/* remote-declaration-watch or declarations-synced-event */
#if (defined(WZ_FEATURE_REMOTE_DECLARATION_WATCH) && WZ_FEATURE_REMOTE_DECLARATION_WATCH == 1) || \
    (defined(WZ_FEATURE_DECLARATIONS_SYNCED_EVENT) && WZ_FEATURE_DECLARATIONS_SYNCED_EVENT == 1)
inline const struct zext_loaned_closure_declaration_event_t *zext_loan(
    const struct zext_owned_closure_declaration_event_t &x) {
  return zext_closure_declaration_event_loan(&x);
}
inline struct zext_moved_closure_declaration_event_t *zext_move(
    struct zext_owned_closure_declaration_event_t &x) {
  return zext_closure_declaration_event_move(&x);
}
inline void zext_drop(struct zext_moved_closure_declaration_event_t *x) {
  zext_closure_declaration_event_drop(x);
}
#endif

/* link-event-cause */
#if defined(Z_FEATURE_CONNECTIVITY) && Z_FEATURE_CONNECTIVITY == 1 && \
    defined(WZ_FEATURE_LINK_EVENT_CAUSE) && WZ_FEATURE_LINK_EVENT_CAUSE == 1
inline const struct zext_loaned_closure_link_event_with_cause_t *zext_loan(
    const struct zext_owned_closure_link_event_with_cause_t &x) {
  return zext_closure_link_event_with_cause_loan(&x);
}
inline struct zext_moved_closure_link_event_with_cause_t *zext_move(
    struct zext_owned_closure_link_event_with_cause_t &x) {
  return zext_closure_link_event_with_cause_move(&x);
}
inline void zext_drop(struct zext_moved_closure_link_event_with_cause_t *x) {
  zext_closure_link_event_with_cause_drop(x);
}
#endif

/* e2e-sender */
#if defined(WZ_FEATURE_E2E_SENDER) && WZ_FEATURE_E2E_SENDER == 1
extern "C" {
ZEXT_API const struct zext_loaned_e2e_sender_t *ZEXT_CALL
zext_e2e_sender_loan(const struct zext_owned_e2e_sender_t *this_);
ZEXT_API struct zext_moved_e2e_sender_t *ZEXT_CALL
zext_e2e_sender_move(struct zext_owned_e2e_sender_t *this_);
ZEXT_API void ZEXT_CALL
zext_e2e_sender_drop(struct zext_moved_e2e_sender_t *this_);
}
inline const struct zext_loaned_e2e_sender_t *zext_loan(
    const struct zext_owned_e2e_sender_t &x) {
  return zext_e2e_sender_loan(&x);
}
inline struct zext_moved_e2e_sender_t *zext_move(
    struct zext_owned_e2e_sender_t &x) {
  return zext_e2e_sender_move(&x);
}
inline void zext_drop(struct zext_moved_e2e_sender_t *x) {
  zext_e2e_sender_drop(x);
}
#endif

/* e2e-receiver */
#if defined(WZ_FEATURE_E2E_RECEIVER) && WZ_FEATURE_E2E_RECEIVER == 1
extern "C" {
ZEXT_API const struct zext_loaned_e2e_receiver_t *ZEXT_CALL
zext_e2e_receiver_loan(const struct zext_owned_e2e_receiver_t *this_);
ZEXT_API struct zext_moved_e2e_receiver_t *ZEXT_CALL
zext_e2e_receiver_move(struct zext_owned_e2e_receiver_t *this_);
ZEXT_API void ZEXT_CALL
zext_e2e_receiver_drop(struct zext_moved_e2e_receiver_t *this_);
}
inline const struct zext_loaned_e2e_receiver_t *zext_loan(
    const struct zext_owned_e2e_receiver_t &x) {
  return zext_e2e_receiver_loan(&x);
}
inline struct zext_moved_e2e_receiver_t *zext_move(
    struct zext_owned_e2e_receiver_t &x) {
  return zext_e2e_receiver_move(&x);
}
inline void zext_drop(struct zext_moved_e2e_receiver_t *x) {
  zext_e2e_receiver_drop(x);
}
#endif

/* e2e-supervision */
#if defined(WZ_FEATURE_E2E_SUPERVISION) && WZ_FEATURE_E2E_SUPERVISION == 1
extern "C" {
ZEXT_API const struct zext_loaned_stream_supervisor_t *ZEXT_CALL
zext_stream_supervisor_loan(const struct zext_owned_stream_supervisor_t *this_);
ZEXT_API struct zext_moved_stream_supervisor_t *ZEXT_CALL
zext_stream_supervisor_move(struct zext_owned_stream_supervisor_t *this_);
ZEXT_API void ZEXT_CALL
zext_stream_supervisor_drop(struct zext_moved_stream_supervisor_t *this_);
}
inline const struct zext_loaned_stream_supervisor_t *zext_loan(
    const struct zext_owned_stream_supervisor_t &x) {
  return zext_stream_supervisor_loan(&x);
}
inline struct zext_moved_stream_supervisor_t *zext_move(
    struct zext_owned_stream_supervisor_t &x) {
  return zext_stream_supervisor_move(&x);
}
inline void zext_drop(struct zext_moved_stream_supervisor_t *x) {
  zext_stream_supervisor_drop(x);
}
inline const struct zext_loaned_closure_stream_loss_t *zext_loan(
    const struct zext_owned_closure_stream_loss_t &x) {
  return zext_closure_stream_loss_loan(&x);
}
inline struct zext_moved_closure_stream_loss_t *zext_move(
    struct zext_owned_closure_stream_loss_t &x) {
  return zext_closure_stream_loss_move(&x);
}
inline void zext_drop(struct zext_moved_closure_stream_loss_t *x) {
  zext_closure_stream_loss_drop(x);
}
#endif

/* replay-cache */
#if defined(WZ_FEATURE_REPLAY_CACHE) && WZ_FEATURE_REPLAY_CACHE == 1
extern "C" {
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
}
inline const struct zext_loaned_replay_publisher_t *zext_loan(
    const struct zext_owned_replay_publisher_t &x) {
  return zext_replay_publisher_loan(&x);
}
inline struct zext_moved_replay_publisher_t *zext_move(
    struct zext_owned_replay_publisher_t &x) {
  return zext_replay_publisher_move(&x);
}
inline void zext_drop(struct zext_moved_replay_publisher_t *x) {
  zext_replay_publisher_drop(x);
}
inline const struct zext_loaned_replay_subscriber_t *zext_loan(
    const struct zext_owned_replay_subscriber_t &x) {
  return zext_replay_subscriber_loan(&x);
}
inline struct zext_moved_replay_subscriber_t *zext_move(
    struct zext_owned_replay_subscriber_t &x) {
  return zext_replay_subscriber_move(&x);
}
inline void zext_drop(struct zext_moved_replay_subscriber_t *x) {
  zext_replay_subscriber_drop(x);
}
inline const struct zext_loaned_closure_replay_sample_t *zext_loan(
    const struct zext_owned_closure_replay_sample_t &x) {
  return zext_closure_replay_sample_loan(&x);
}
inline struct zext_moved_closure_replay_sample_t *zext_move(
    struct zext_owned_closure_replay_sample_t &x) {
  return zext_closure_replay_sample_move(&x);
}
inline void zext_drop(struct zext_moved_closure_replay_sample_t *x) {
  zext_closure_replay_sample_drop(x);
}
#endif

/* message-catalog */
#if defined(WZ_FEATURE_MESSAGE_CATALOG) && WZ_FEATURE_MESSAGE_CATALOG == 1
extern "C" {
ZEXT_API const struct zext_loaned_message_catalog_t *ZEXT_CALL
zext_message_catalog_loan(const struct zext_owned_message_catalog_t *this_);
ZEXT_API struct zext_moved_message_catalog_t *ZEXT_CALL
zext_message_catalog_move(struct zext_owned_message_catalog_t *this_);
ZEXT_API void ZEXT_CALL
zext_message_catalog_drop(struct zext_moved_message_catalog_t *this_);
}
inline const struct zext_loaned_message_catalog_t *zext_loan(
    const struct zext_owned_message_catalog_t &x) {
  return zext_message_catalog_loan(&x);
}
inline struct zext_moved_message_catalog_t *zext_move(
    struct zext_owned_message_catalog_t &x) {
  return zext_message_catalog_move(&x);
}
inline void zext_drop(struct zext_moved_message_catalog_t *x) {
  zext_message_catalog_drop(x);
}
#endif

/* instance-key */
#if defined(WZ_FEATURE_INSTANCE_KEY) && WZ_FEATURE_INSTANCE_KEY == 1
extern "C" {
ZEXT_API const struct zext_loaned_instance_keyer_t *ZEXT_CALL
zext_instance_keyer_loan(const struct zext_owned_instance_keyer_t *this_);
ZEXT_API struct zext_moved_instance_keyer_t *ZEXT_CALL
zext_instance_keyer_move(struct zext_owned_instance_keyer_t *this_);
ZEXT_API void ZEXT_CALL
zext_instance_keyer_drop(struct zext_moved_instance_keyer_t *this_);
}
inline const struct zext_loaned_instance_keyer_t *zext_loan(
    const struct zext_owned_instance_keyer_t &x) {
  return zext_instance_keyer_loan(&x);
}
inline struct zext_moved_instance_keyer_t *zext_move(
    struct zext_owned_instance_keyer_t &x) {
  return zext_instance_keyer_move(&x);
}
inline void zext_drop(struct zext_moved_instance_keyer_t *x) {
  zext_instance_keyer_drop(x);
}
#endif

/* message-payload */
#if defined(WZ_FEATURE_MESSAGE_PAYLOAD) && WZ_FEATURE_MESSAGE_PAYLOAD == 1
extern "C" {
ZEXT_API const struct zext_loaned_payload_schema_t *ZEXT_CALL
zext_payload_schema_loan(const struct zext_owned_payload_schema_t *this_);
ZEXT_API struct zext_moved_payload_schema_t *ZEXT_CALL
zext_payload_schema_move(struct zext_owned_payload_schema_t *this_);
ZEXT_API void ZEXT_CALL
zext_payload_schema_drop(struct zext_moved_payload_schema_t *this_);
ZEXT_API const struct zext_loaned_message_payload_t *ZEXT_CALL
zext_message_payload_loan(const struct zext_owned_message_payload_t *this_);
ZEXT_API struct zext_moved_message_payload_t *ZEXT_CALL
zext_message_payload_move(struct zext_owned_message_payload_t *this_);
ZEXT_API void ZEXT_CALL
zext_message_payload_drop(struct zext_moved_message_payload_t *this_);
}
inline const struct zext_loaned_payload_schema_t *zext_loan(
    const struct zext_owned_payload_schema_t &x) {
  return zext_payload_schema_loan(&x);
}
inline struct zext_moved_payload_schema_t *zext_move(
    struct zext_owned_payload_schema_t &x) {
  return zext_payload_schema_move(&x);
}
inline void zext_drop(struct zext_moved_payload_schema_t *x) {
  zext_payload_schema_drop(x);
}
inline const struct zext_loaned_message_payload_t *zext_loan(
    const struct zext_owned_message_payload_t &x) {
  return zext_message_payload_loan(&x);
}
inline struct zext_moved_message_payload_t *zext_move(
    struct zext_owned_message_payload_t &x) {
  return zext_message_payload_move(&x);
}
inline void zext_drop(struct zext_moved_message_payload_t *x) {
  zext_message_payload_drop(x);
}
#endif

#elif defined(__STDC_VERSION__) && __STDC_VERSION__ >= 201112L

/* Declared and never defined: no expression has this type, so the first
 * association of every list matches nothing, and a list whose capabilities
 * are all off is still a list. */
struct zext_internal_generic_none;

/* app-transport */
#if defined(WZ_FEATURE_APP_TRANSPORT) && WZ_FEATURE_APP_TRANSPORT == 1
#define zext_internal_generic_app_transport_loan \
    , zext_owned_transport_t : zext_transport_loan
#define zext_internal_generic_app_transport_move \
    , zext_owned_transport_t : zext_transport_move
#define zext_internal_generic_app_transport_drop \
    , zext_moved_transport_t * : zext_transport_drop
#else
#define zext_internal_generic_app_transport_loan
#define zext_internal_generic_app_transport_move
#define zext_internal_generic_app_transport_drop
#endif

/* segment-sender */
#if defined(WZ_FEATURE_SEGMENT_SENDER) && WZ_FEATURE_SEGMENT_SENDER == 1
#define zext_internal_generic_segment_sender_loan \
    , zext_owned_segment_sender_t : zext_segment_sender_loan
#define zext_internal_generic_segment_sender_move \
    , zext_owned_segment_sender_t : zext_segment_sender_move
#define zext_internal_generic_segment_sender_drop \
    , zext_moved_segment_sender_t * : zext_segment_sender_drop
#else
#define zext_internal_generic_segment_sender_loan
#define zext_internal_generic_segment_sender_move
#define zext_internal_generic_segment_sender_drop
#endif

/* placed-channels */
#if defined(WZ_FEATURE_PLACED_CHANNELS) && WZ_FEATURE_PLACED_CHANNELS == 1
#define zext_internal_generic_placed_channels_loan \
    , zext_owned_channel_sample_t : zext_channel_sample_loan
#define zext_internal_generic_placed_channels_move \
    , zext_owned_channel_sample_t : zext_channel_sample_move
#define zext_internal_generic_placed_channels_drop \
    , zext_moved_channel_sample_t * : zext_channel_sample_drop
#else
#define zext_internal_generic_placed_channels_loan
#define zext_internal_generic_placed_channels_move
#define zext_internal_generic_placed_channels_drop
#endif

/* placed-channels with Z_FEATURE_QUERYABLE */
#if defined(WZ_FEATURE_PLACED_CHANNELS) && WZ_FEATURE_PLACED_CHANNELS == 1 && \
    defined(Z_FEATURE_QUERYABLE) && Z_FEATURE_QUERYABLE == 1
#define zext_internal_generic_placed_channels_query_loan \
    , zext_owned_channel_query_t : zext_channel_query_loan
#define zext_internal_generic_placed_channels_query_move \
    , zext_owned_channel_query_t : zext_channel_query_move
#define zext_internal_generic_placed_channels_query_drop \
    , zext_moved_channel_query_t * : zext_channel_query_drop
#else
#define zext_internal_generic_placed_channels_query_loan
#define zext_internal_generic_placed_channels_query_move
#define zext_internal_generic_placed_channels_query_drop
#endif

/* placed-channels with Z_FEATURE_QUERY */
#if defined(WZ_FEATURE_PLACED_CHANNELS) && WZ_FEATURE_PLACED_CHANNELS == 1 && \
    defined(Z_FEATURE_QUERY) && Z_FEATURE_QUERY == 1
#define zext_internal_generic_placed_channels_reply_loan \
    , zext_owned_channel_reply_t : zext_channel_reply_loan
#define zext_internal_generic_placed_channels_reply_move \
    , zext_owned_channel_reply_t : zext_channel_reply_move
#define zext_internal_generic_placed_channels_reply_drop \
    , zext_moved_channel_reply_t * : zext_channel_reply_drop
#else
#define zext_internal_generic_placed_channels_reply_loan
#define zext_internal_generic_placed_channels_reply_move
#define zext_internal_generic_placed_channels_reply_drop
#endif

/* time-base */
#if defined(WZ_FEATURE_TIME_BASE) && WZ_FEATURE_TIME_BASE == 1
#define zext_internal_generic_time_base_loan \
    , zext_owned_time_base_t : zext_time_base_loan
#define zext_internal_generic_time_base_move \
    , zext_owned_time_base_t : zext_time_base_move
#define zext_internal_generic_time_base_drop \
    , zext_moved_time_base_t * : zext_time_base_drop
#else
#define zext_internal_generic_time_base_loan
#define zext_internal_generic_time_base_move
#define zext_internal_generic_time_base_drop
#endif

/* supervision */
#if defined(WZ_FEATURE_SUPERVISION) && WZ_FEATURE_SUPERVISION == 1
#define zext_internal_generic_supervision_loan \
    , zext_owned_closure_supervision_t : zext_closure_supervision_loan
#define zext_internal_generic_supervision_move \
    , zext_owned_closure_supervision_t : zext_closure_supervision_move
#define zext_internal_generic_supervision_drop \
    , zext_moved_closure_supervision_t * : zext_closure_supervision_drop
#else
#define zext_internal_generic_supervision_loan
#define zext_internal_generic_supervision_move
#define zext_internal_generic_supervision_drop
#endif

/* remote-declaration-watch or declarations-synced-event */
#if (defined(WZ_FEATURE_REMOTE_DECLARATION_WATCH) && WZ_FEATURE_REMOTE_DECLARATION_WATCH == 1) || \
    (defined(WZ_FEATURE_DECLARATIONS_SYNCED_EVENT) && WZ_FEATURE_DECLARATIONS_SYNCED_EVENT == 1)
#define zext_internal_generic_declaration_watch_loan \
    , zext_owned_closure_declaration_event_t : zext_closure_declaration_event_loan
#define zext_internal_generic_declaration_watch_move \
    , zext_owned_closure_declaration_event_t : zext_closure_declaration_event_move
#define zext_internal_generic_declaration_watch_drop \
    , zext_moved_closure_declaration_event_t * : zext_closure_declaration_event_drop
#else
#define zext_internal_generic_declaration_watch_loan
#define zext_internal_generic_declaration_watch_move
#define zext_internal_generic_declaration_watch_drop
#endif

/* link-event-cause */
#if defined(Z_FEATURE_CONNECTIVITY) && Z_FEATURE_CONNECTIVITY == 1 && \
    defined(WZ_FEATURE_LINK_EVENT_CAUSE) && WZ_FEATURE_LINK_EVENT_CAUSE == 1
#define zext_internal_generic_link_event_cause_loan \
    , zext_owned_closure_link_event_with_cause_t : zext_closure_link_event_with_cause_loan
#define zext_internal_generic_link_event_cause_move \
    , zext_owned_closure_link_event_with_cause_t : zext_closure_link_event_with_cause_move
#define zext_internal_generic_link_event_cause_drop \
    , zext_moved_closure_link_event_with_cause_t * : zext_closure_link_event_with_cause_drop
#else
#define zext_internal_generic_link_event_cause_loan
#define zext_internal_generic_link_event_cause_move
#define zext_internal_generic_link_event_cause_drop
#endif

/* e2e-sender */
#if defined(WZ_FEATURE_E2E_SENDER) && WZ_FEATURE_E2E_SENDER == 1
#define zext_internal_generic_e2e_sender_loan \
    , zext_owned_e2e_sender_t : zext_e2e_sender_loan
#define zext_internal_generic_e2e_sender_move \
    , zext_owned_e2e_sender_t : zext_e2e_sender_move
#define zext_internal_generic_e2e_sender_drop \
    , zext_moved_e2e_sender_t * : zext_e2e_sender_drop
#else
#define zext_internal_generic_e2e_sender_loan
#define zext_internal_generic_e2e_sender_move
#define zext_internal_generic_e2e_sender_drop
#endif

/* e2e-receiver */
#if defined(WZ_FEATURE_E2E_RECEIVER) && WZ_FEATURE_E2E_RECEIVER == 1
#define zext_internal_generic_e2e_receiver_loan \
    , zext_owned_e2e_receiver_t : zext_e2e_receiver_loan
#define zext_internal_generic_e2e_receiver_move \
    , zext_owned_e2e_receiver_t : zext_e2e_receiver_move
#define zext_internal_generic_e2e_receiver_drop \
    , zext_moved_e2e_receiver_t * : zext_e2e_receiver_drop
#else
#define zext_internal_generic_e2e_receiver_loan
#define zext_internal_generic_e2e_receiver_move
#define zext_internal_generic_e2e_receiver_drop
#endif

/* e2e-supervision */
#if defined(WZ_FEATURE_E2E_SUPERVISION) && WZ_FEATURE_E2E_SUPERVISION == 1
#define zext_internal_generic_e2e_supervision_loan \
    , zext_owned_stream_supervisor_t : zext_stream_supervisor_loan \
    , zext_owned_closure_stream_loss_t : zext_closure_stream_loss_loan
#define zext_internal_generic_e2e_supervision_move \
    , zext_owned_stream_supervisor_t : zext_stream_supervisor_move \
    , zext_owned_closure_stream_loss_t : zext_closure_stream_loss_move
#define zext_internal_generic_e2e_supervision_drop \
    , zext_moved_stream_supervisor_t * : zext_stream_supervisor_drop \
    , zext_moved_closure_stream_loss_t * : zext_closure_stream_loss_drop
#else
#define zext_internal_generic_e2e_supervision_loan
#define zext_internal_generic_e2e_supervision_move
#define zext_internal_generic_e2e_supervision_drop
#endif

/* replay-cache */
#if defined(WZ_FEATURE_REPLAY_CACHE) && WZ_FEATURE_REPLAY_CACHE == 1
#define zext_internal_generic_replay_cache_loan \
    , zext_owned_replay_publisher_t : zext_replay_publisher_loan \
    , zext_owned_replay_subscriber_t : zext_replay_subscriber_loan \
    , zext_owned_closure_replay_sample_t : zext_closure_replay_sample_loan
#define zext_internal_generic_replay_cache_move \
    , zext_owned_replay_publisher_t : zext_replay_publisher_move \
    , zext_owned_replay_subscriber_t : zext_replay_subscriber_move \
    , zext_owned_closure_replay_sample_t : zext_closure_replay_sample_move
#define zext_internal_generic_replay_cache_drop \
    , zext_moved_replay_publisher_t * : zext_replay_publisher_drop \
    , zext_moved_replay_subscriber_t * : zext_replay_subscriber_drop \
    , zext_moved_closure_replay_sample_t * : zext_closure_replay_sample_drop
#else
#define zext_internal_generic_replay_cache_loan
#define zext_internal_generic_replay_cache_move
#define zext_internal_generic_replay_cache_drop
#endif

/* message-catalog */
#if defined(WZ_FEATURE_MESSAGE_CATALOG) && WZ_FEATURE_MESSAGE_CATALOG == 1
#define zext_internal_generic_message_catalog_loan \
    , zext_owned_message_catalog_t : zext_message_catalog_loan
#define zext_internal_generic_message_catalog_move \
    , zext_owned_message_catalog_t : zext_message_catalog_move
#define zext_internal_generic_message_catalog_drop \
    , zext_moved_message_catalog_t * : zext_message_catalog_drop
#else
#define zext_internal_generic_message_catalog_loan
#define zext_internal_generic_message_catalog_move
#define zext_internal_generic_message_catalog_drop
#endif

/* instance-key */
#if defined(WZ_FEATURE_INSTANCE_KEY) && WZ_FEATURE_INSTANCE_KEY == 1
#define zext_internal_generic_instance_key_loan \
    , zext_owned_instance_keyer_t : zext_instance_keyer_loan
#define zext_internal_generic_instance_key_move \
    , zext_owned_instance_keyer_t : zext_instance_keyer_move
#define zext_internal_generic_instance_key_drop \
    , zext_moved_instance_keyer_t * : zext_instance_keyer_drop
#else
#define zext_internal_generic_instance_key_loan
#define zext_internal_generic_instance_key_move
#define zext_internal_generic_instance_key_drop
#endif

/* message-payload */
#if defined(WZ_FEATURE_MESSAGE_PAYLOAD) && WZ_FEATURE_MESSAGE_PAYLOAD == 1
#define zext_internal_generic_message_payload_loan \
    , zext_owned_payload_schema_t : zext_payload_schema_loan \
    , zext_owned_message_payload_t : zext_message_payload_loan
#define zext_internal_generic_message_payload_move \
    , zext_owned_payload_schema_t : zext_payload_schema_move \
    , zext_owned_message_payload_t : zext_message_payload_move
#define zext_internal_generic_message_payload_drop \
    , zext_moved_payload_schema_t * : zext_payload_schema_drop \
    , zext_moved_message_payload_t * : zext_message_payload_drop
#else
#define zext_internal_generic_message_payload_loan
#define zext_internal_generic_message_payload_move
#define zext_internal_generic_message_payload_drop
#endif

#define zext_loan(x) \
  _Generic((x), struct zext_internal_generic_none *: 0 \
      zext_internal_generic_app_transport_loan \
      zext_internal_generic_segment_sender_loan \
      zext_internal_generic_placed_channels_loan \
      zext_internal_generic_placed_channels_query_loan \
      zext_internal_generic_placed_channels_reply_loan \
      zext_internal_generic_time_base_loan \
      zext_internal_generic_supervision_loan \
      zext_internal_generic_declaration_watch_loan \
      zext_internal_generic_link_event_cause_loan \
      zext_internal_generic_e2e_sender_loan \
      zext_internal_generic_e2e_receiver_loan \
      zext_internal_generic_e2e_supervision_loan \
      zext_internal_generic_replay_cache_loan \
      zext_internal_generic_message_catalog_loan \
      zext_internal_generic_instance_key_loan \
      zext_internal_generic_message_payload_loan)(&x)
#define zext_loan_mut(x) \
  _Generic((x), struct zext_internal_generic_none *: 0)(&x)
#define zext_move(x)                                                    \
  _Generic((x), struct zext_internal_generic_none *: 0 \
      zext_internal_generic_app_transport_move \
      zext_internal_generic_segment_sender_move \
      zext_internal_generic_placed_channels_move \
      zext_internal_generic_placed_channels_query_move \
      zext_internal_generic_placed_channels_reply_move \
      zext_internal_generic_time_base_move \
      zext_internal_generic_supervision_move \
      zext_internal_generic_declaration_watch_move \
      zext_internal_generic_link_event_cause_move \
      zext_internal_generic_e2e_sender_move \
      zext_internal_generic_e2e_receiver_move \
      zext_internal_generic_e2e_supervision_move \
      zext_internal_generic_replay_cache_move \
      zext_internal_generic_message_catalog_move \
      zext_internal_generic_instance_key_move \
      zext_internal_generic_message_payload_move)(&x)
#define zext_drop(x)                                                    \
  _Generic((x), struct zext_internal_generic_none *: 0 \
      zext_internal_generic_app_transport_drop \
      zext_internal_generic_segment_sender_drop \
      zext_internal_generic_placed_channels_drop \
      zext_internal_generic_placed_channels_query_drop \
      zext_internal_generic_placed_channels_reply_drop \
      zext_internal_generic_time_base_drop \
      zext_internal_generic_supervision_drop \
      zext_internal_generic_declaration_watch_drop \
      zext_internal_generic_link_event_cause_drop \
      zext_internal_generic_e2e_sender_drop \
      zext_internal_generic_e2e_receiver_drop \
      zext_internal_generic_e2e_supervision_drop \
      zext_internal_generic_replay_cache_drop \
      zext_internal_generic_message_catalog_drop \
      zext_internal_generic_instance_key_drop \
      zext_internal_generic_message_payload_drop)(x)

#endif /* __cplusplus, C11 */

#endif /* INCLUDE_ZEXT_HANDLES_H */
