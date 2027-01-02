/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * zext/memory.h -- where the library's memory lies: fixed pools for its
 * objects, channels in the program's memory, the TLS library's memory, a
 * program's memory for an area of the library, the most memory a session
 * holds, an advanced publisher's history, a session's region and a scout's
 * window.
 *
 * Memory a program hands to one of these functions is that function's alone
 * until it is given back: no two spans lent at once overlap. The library does
 * not look for one that does.
 *
 * Part of zext.h, whose opening comment states the rules every declaration
 * here follows; a program includes zext.h after zenoh-pico.h.
 */

#ifndef INCLUDE_ZEXT_MEMORY_H
#define INCLUDE_ZEXT_MEMORY_H

#include "api.h"
#include "errors.h"
#include "handles.h"

#ifdef __cplusplus
extern "C" {
#endif

/* ================================================ fixed pools for the library's objects
 *
 * The objects a program holds that no session holds for it: the object behind
 * each owned handle of a session, a publisher, a subscriber, a queryable, a
 * liveliness token or subscriber, behind an owned sample, reply, reply error,
 * query or payload, and the configs and
 * kept hellos (z_hello_clone) a program makes before any session. They are taken from fixed pools reserved
 * once, in place of the heap, so that the program makes no allocation for
 * them while it runs. The library has the pools in every build, reserved by
 * its first object from the build's limits; these
 * functions, which let a program reserve them with counts of its own and read
 * what they hold, are Stable and present only in a
 * build with the object-pool capability; zext_object_pool_place also needs
 * object-pool-region.
 *
 * THE POOLS. One per kind of object, of as many slots as its count, each
 * slot the object's own size rounded up to 16 bytes. The pool of one kind
 * never lends a slot to another, so each kind holds what was stated for it
 * and no more. zext_object_pool_get_class reports the pools by size class, of
 * ZEXT_OBJECT_POOL_CLASSES classes whose largest slots are 16 bytes, then
 * each twice the one before: the kinds' pools whose slots a class holds
 * together, with the bytes their slots take. A pool of slots larger than the
 * largest class is reported by none.
 *
 * THE PAYLOAD ARENA. Since revision @abi-revision(payload-arena-bytes): the
 * bytes the owned payloads, strings and slices carry lie beside the pools, in
 * one arena of payload_bytes bytes, its allocator's control among them. A
 * payload takes a block of its own bytes and a 16-byte head, refused only
 * when no free block holds it; an arena of 0 bytes refuses every one. The
 * arena is reported by its own kind, ZEXT_OBJECT_POOL_KIND_PAYLOAD, in bytes,
 * and by no size class.
 *
 * THE COUNTS. The program states how many of each object it holds at once.
 * The counts of gets and liveliness_gets are per session and are multiplied
 * by sessions; the rest are for all sessions together. A publisher, a
 * querier, a subscriber, a queryable, a liveliness token, a liveliness
 * subscriber, a matching listener, a declaration watch and a
 * transport and a link events listener take no slot: the handle of one is
 * its session and its row in that session's table (a publisher's and a
 * querier's, its write filter's; a transport or a link events listener's,
 * its session's hub's), which MAX_PUBLISHERS, MAX_QUERIERS,
 * MAX_SUBSCRIPTIONS, MAX_QUERYABLES, MAX_LOCAL_TOKENS,
 * MAX_LIVELINESS_SUBSCRIPTIONS, MAX_MATCHING_LISTENERS, MAX_DECL_WATCHES,
 * MAX_TRANSPORT_EVENTS_LISTENERS and MAX_LINK_EVENTS_LISTENERS bound, so
 * their counts are accepted with any value and have no effect. Nor does a
 * declared key expression take a slot: it is the program's own
 * z_owned_keyexpr_t, its text in its session's key arena and its declaration
 * a row MAX_DECLARED_KEYEXPRS bounds, so keyexprs is accepted with any value
 * and has no effect. A session's pending gets, liveliness gets among them,
 * are bounded by the one limit it opens under (MAX_PENDING_QUERIES), so gets
 * and liveliness_gets are added up: a sum above the limit's bound is held to
 * it, either count left 0 takes the bound for the two, and a count left 0
 * whose limit holds no bound is refused. The other counts are as stated, 0
 * being none, so a program that reserves its own pools states the configs it
 * opens from and the bytes of the payload arena its payloads take. A count of
 * an object the build has none of is not read.
 *
 * Since revision @abi-revision(pooled-cancellation-tokens): the cancellation
 * tokens (z_cancellation_token_new) lie in a pool of their own,
 * cancellation_tokens slots for all sessions together, each held from its new
 * until its last handle and the last get it was handed to let go. The build's
 * pools hold HELD_SESSIONS times MAX_PENDING_QUERIES. The pool has no number of
 * zext_object_pool_get_kind: its size class reports it.
 *
 * THE SIZE. The counts are a sized struct (SIZED STRUCTS, in zext.h): every
 * function that reads them refuses a struct_size short of the struct with
 * Z_EINVAL, and a longer struct with a byte set past this library's with
 * ZEXT_ERR_UNSUPPORTED, and then sizes and reserves nothing.
 *
 * RESERVING. With nothing reserved, the first object the program makes
 * reserves the build's pools: HELD_SESSIONS sessions, each with the entities
 * its limits admit, HELD_SAMPLES, HELD_REPLIES, HELD_QUERIES and
 * HELD_ENCODINGS of the owned values, HELD_CONFIGS configs, HELD_HELLOS
 * kept hellos, and an arena of HELD_PAYLOAD_BYTES bytes. A program that
 * states counts of
 * its own reserves them before its first object instead. On a host the pages
 * of those pools are taken as they are written, so the defaults are as many
 * as a program may fill; in an image, and in memory a program provides for
 * the pools (zext_memory_provide), which are taken whole, a build at those
 * defaults reserves 18 samples, 18 replies, 18 queries and the bytes of 256
 * blocks of 64, 32 of 1,040 and 20 of the largest message instead.
 *
 * GIVING BACK. The build's pools lie in one block of the memory the library
 * reserves its sessions' arenas from: on a POSIX host or Windows the
 * system's fresh pages (mmap, VirtualAlloc), in an image its heap. The block
 * is held from the first object to zext_object_pool_release, the one
 * function that gives it back: closing every session and letting go of
 * every object frees their slots and keeps the block, so the objects made
 * after take no new memory. A program that never calls it, as zenoh-pico's
 * examples do not, and every program of a build without the object-pool
 * capability, which has no such function, holds the block until the process
 * ends, when the system takes it back. On a host the block is no block of the heap, so a
 * checker of the heap (valgrind's memcheck) does not report it; the
 * process's list of its mappings does.
 *
 * RUNNING. Nothing falls back to the heap. A pool with no free slot, or a
 * build's reservation its memory cannot give, refuses the object: the call that
 * wanted it answers ZEXT_ERR_SYSTEM_OUT_OF_MEMORY having made, opened, declared
 * or held nothing (z_config_default, z_config_clone, z_hello_clone, z_open,
 * z_declare_querier, z_declare_keyexpr, the clone and
 * take_from_loaned of a sample, reply, reply error or query, and the
 * constructors and copies of a payload, a string, a slice or an encoding,
 * which leave it null, z_bytes_writer_empty and ze_serializer_empty,
 * which leave the writer null, and, in a build with object-pool,
 * z_cancellation_token_new, which leaves the token null; an encoding whose
 * schema is longer than
 * MAX_ENCODING_SCHEMA_BYTES is refused the same way). An object let go frees
 * its slot. Key expressions not declared, the handles of strings, slices and
 * string arrays, closures and the handles of the other zext functions are the
 * heap's in either build. */
#define ZEXT_OBJECT_POOL_CLASSES ((size_t)11)

/* How many of each object the program holds at once (THE COUNTS, above), a
 * sized struct (THE SIZE), read by the functions that size and reserve the
 * pools. */
typedef struct zext_object_pool_counts_t {
  size_t struct_size; /* sizeof(zext_object_pool_counts_t), set by the
                       * program */
  size_t sessions;
  size_t publishers;  /* accepted, any value, and has no effect (THE
                       * COUNTS) */
  size_t subscribers; /* as publishers */
  size_t queryables;  /* as subscribers */
  size_t liveliness_tokens; /* as subscribers */
  size_t liveliness_subscribers; /* as subscribers */
  size_t samples;
  size_t replies;
  size_t queries;
  size_t bytes; /* accepted, any value, and has no effect: an owned
                 * payload lies in its own value and takes no slot, only
                 * a block of the payload arena for its bytes */
  size_t configs;
  size_t hellos;
  size_t payload_bytes; /* the payload arena's bytes; 0: none */
  size_t queriers; /* as subscribers */
  size_t keyexprs; /* accepted, any value, and has no effect */
  size_t encodings;
  size_t gets;
  size_t liveliness_gets; /* added to gets (THE COUNTS) */
  size_t matching_listeners; /* as subscribers */
  size_t decl_watches; /* as subscribers */
  size_t transport_events_listeners; /* as subscribers */
  size_t link_events_listeners; /* as subscribers */
  size_t writers; /* accepted, any value, and has no effect: a bytes writer
                   * or a serializer lies in its own struct and takes no
                   * slot, only blocks of the payload arena for its bytes */
  size_t cancellation_tokens; /* for all sessions together; 0: none */
} zext_object_pool_counts_t;

/* The report of one size class of the pools, written by
 * zext_object_pool_get_class: the bytes of its largest slot, its slots, those
 * in use, the most in use at once, the objects it refused, the bytes its
 * slots take and how many of those are committed: all of them, or, on Windows
 * and in a build with the commit-rows capability, those the build guarantees
 * (HELD_COMMITTED_SLOTS) and each past them once it is first taken, the object
 * whose slot the system has no memory for refused. For counts a program
 * reserved itself committed_bytes is bytes. */
typedef struct zext_object_pool_class_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  size_t slot_bytes;
  size_t slots;
  size_t in_use;
  size_t high_water;
  size_t refused;
  size_t bytes;
  size_t committed_bytes; /* of bytes, the ones committed */
} zext_object_pool_class_t;

/* The bytes the pools of counts take with the library's context at their
 * head, wherever the memory starts, in out (0 on every error): what
 * zext_object_pool_place needs. Z_OK; ZEXT_ERR_NULL for a NULL argument; ZEXT_ERR_CONFIG_INVALID_VALUE for counts that make no pool (a
 * count left 0 whose limit holds no bound, or no slot at all);
 * ZEXT_ERR_SYSTEM_OUT_OF_MEMORY for more than the address space holds;
 * Z_EINVAL for a struct_size short of the base (THE SIZE). Requires: the
 * object-pool capability. */
#if defined(ZEXT_FEATURE_OBJECT_POOL) && ZEXT_FEATURE_OBJECT_POOL == 1
ZEXT_API z_result_t ZEXT_CALL zext_object_pool_storage_size(
    const zext_object_pool_counts_t *counts, size_t *out);

/* Reserve the pools of counts, in one block of the heap or of the memory
 * zext_memory_provide names for them. Z_OK;
 * ZEXT_ERR_NULL for a NULL counts; ZEXT_ERR_CONFIG_INVALID_VALUE for counts that
 * make no pool; ZEXT_ERR_SYSTEM_OUT_OF_MEMORY when that has not the
 * memory; Z_EINVAL when pools are reserved already, or for a struct_size
 * short of the base (THE SIZE). A refusal leaves the memory as it was.
 * Requires: the object-pool capability. */
ZEXT_API z_result_t ZEXT_CALL
zext_object_pool_reserve(const zext_object_pool_counts_t *counts);

/* Reserve the pools of counts over the len bytes at base, which may start at
 * any address since revision @abi-revision(storages-anywhere), the library's
 * context at their head. The program hands them over until
 * zext_object_pool_release and must not touch them meanwhile.
 * Z_OK; ZEXT_ERR_NULL for a NULL argument; ZEXT_ERR_CONFIG_INVALID_VALUE for
 * counts that make no pool; Z_EINVAL when pools are reserved already, for a
 * struct_size short of the base (THE SIZE), or for a len under what
 * zext_object_pool_storage_size answers (since revision
 * @abi-revision(short-storage-answers)). A refused call writes
 * nothing at base. Requires: the object-pool and object-pool-region
 * capabilities. */
#if defined(ZEXT_FEATURE_OBJECT_POOL_REGION) && ZEXT_FEATURE_OBJECT_POOL_REGION == 1
ZEXT_API z_result_t ZEXT_CALL
zext_object_pool_place(void *base, size_t len,
                       const zext_object_pool_counts_t *counts);
#endif

/* The pools of size class (0 to ZEXT_OBJECT_POOL_CLASSES - 1) together, in
 * out: the class's largest slot (slot_bytes; each slot of an object is the
 * object's own size, rounded up to 16 bytes, so the slots of one class
 * differ), and while pools are reserved their slots, the bytes those take
 * (bytes), those in use, the most in use at once and the objects they
 * refused. Z_OK; ZEXT_ERR_NULL for a NULL out; Z_EINVAL for a class past the
 * library's last, which ends a walk of them: ZEXT_OBJECT_POOL_CLASSES is how
 * many this header knows, and may grow. Requires: the object-pool capability. */
ZEXT_API z_result_t ZEXT_CALL zext_object_pool_get_class(
    size_t class_index, zext_object_pool_class_t *out);

/* Give the pools up, the one function that gives their memory back: the
 * build's pools' goes back to the memory it was reserved from (GIVING BACK,
 * above), that of zext_object_pool_reserve to the heap, and the program's
 * (zext_object_pool_place) is the program's again; the next object reserves
 * the build's pools again. Z_OK, also when none are reserved; Z_EINVAL while
 * an object is held in them or a session is open, or while a sink is set on
 * the library's log, which their block's head holds (log-sink), or while that
 * sink's write or drop runs, which keeps them. A thread writing a record into
 * the log is waited for, and the block goes back once it is done. The clocks
 * the program registered go with the registry, and their drops run before this
 * returns, or as the last read of each does (zext_clock_source_register): this
 * waits for no read, so what a clock's context points to is let go of in its
 * drop and not because this returned.
 * Requires: the object-pool capability. */
ZEXT_API z_result_t ZEXT_CALL zext_object_pool_release(void);
#endif /* ZEXT_FEATURE_OBJECT_POOL */

/* ================================================ channels in the program's memory
 *
 * Channels for samples, queries and replies whose every part lies in memory
 * the program hands over: zenoh-pico's channels (z_fifo_channel_*_new,
 * z_ring_channel_*_new) take their cell, their counter, their places and a
 * cell per element from the heap, a full fifo waits for the program or drops
 * unseen, and their receive waits with no bound or not at all. Present only in
 * a build with the placed-channels capability.
 *
 * Before you undeclare a subscriber whose zenoh-pico fifo channel is full, drop
 * the channel's handler or empty the channel: the undeclare waits for the
 * callback, and the callback for a place in the channel.
 *
 * THE STORAGE. zext_channel_K_storage_size answers, in out, the bytes a
 * channel of options takes (its state and capacity places of
 * sizeof(z_owned_K_t)), and zext_channel_K_new_in writes callback, a closure
 * of the kind, and channel, the handle, laying the channel out over the
 * program's storage of len bytes. Ask the size at run time: the state is the
 * library's, and a later library may lay it out otherwise. The storage may
 * start at any address, since revision @abi-revision(channel-storage-anywhere),
 * before which it was aligned to 16, and hold anything. It is the library's
 * until both the handle and the callback have been dropped;
 * zext_channel_storage_held answers whether it still is.
 *
 * THE SLOTS. new_in also takes, from the library's payload memory, capacity
 * slots of element_bytes each (0: the largest element a session delivers),
 * all or none, and answers ZEXT_ERR_SYSTEM_OUT_OF_MEMORY when that memory has
 * no room for them. Every element the callback keeps is copied into a free
 * slot and into no other payload memory; an element the program received
 * keeps its slot until the program drops it. The slots go back once the
 * channel is dropped and the last element it kept has been dropped.
 *
 * THE CALLBACK goes to any function that takes a closure of its kind (a
 * subscriber, a liveliness or advanced subscriber, a queryable, z_get,
 * z_querier_get, z_liveliness_get) or is dropped. Each call keeps a copy of
 * the element it is lent, as z_K_take_from_loaned does, in a free slot and
 * the next free place; it never waits and calls no code of the program. With
 * every place held, or every slot in use by the elements held and the ones the
 * program holds, ZEXT_CHANNEL_FULL_REFUSE refuses the newest without copying
 * it and ZEXT_CHANNEL_FULL_DROP_OLDEST drops the oldest held; an element whose
 * copy is past element_bytes is refused by either policy; a copy refused for
 * want of room (a full object pool) leaves the channel as it was. With max_bytes set, an element whose payload
 * would take the payload bytes held past it is handled as a full channel's,
 * the ring dropping its oldest until the newest fits, and one whose payload
 * alone is past it is refused by either policy; a program that wants a worker
 * per link makes a channel per link and routes by zext_sample_get_link_peer. Each is counted (zext_channel_counts_t). Its
 * drop closes the channel; once the handle is dropped it keeps nothing.
 *
 * THE RECEIVES null out, then move the oldest element into it: Z_OK. With
 * nothing held, try_recv answers Z_CHANNEL_NODATA at once. A closed channel
 * with nothing held answers Z_CHANNEL_DISCONNECTED. ZEXT_ERR_NULL for a NULL
 * channel or out, or a channel in its null state.
 * @arm(multi-threaded)
 * recv, with nothing held, waits for an element or the close until deadline, an
 * absolute reading of the clock z_clock_now reads, and answers
 * Z_CHANNEL_NODATA once it has passed (to the microsecond); a NULL deadline
 * waits with no bound. An element held when the call begins is taken even past
 * the deadline. A wait on the thread that would deliver (a session's drive
 * thread, a callback) is answered only by its deadline or another thread's put.
 * @arm-end
 *
 * NO HEAP. new_in takes its slots from the payload memory, the callback's
 * copy a slot and an object of the pool, and the receives, get_counts and
 * drop allocate nothing. */
typedef uint8_t zext_channel_full_t;
#define ZEXT_CHANNEL_FULL_REFUSE ((zext_channel_full_t)0) /* the newest
                                                     refused, the held kept */
#define ZEXT_CHANNEL_FULL_DROP_OLDEST ((zext_channel_full_t)1) /* the oldest
                                                       held dropped for it */

/* Read under SIZED STRUCTS, and written by zext_channel_options_default:
 * zero it and set struct_size before asking for the defaults. 40 bytes on a
 * 64-bit target, 20 on a 32-bit one. */
typedef struct zext_channel_options_t {
  size_t struct_size;       /* sizeof this struct, set by the program */
  size_t capacity;          /* elements held at once, at least 1; the
                               largest payloads held at once, as many as
                               the payload memory admits */
  size_t max_bytes;         /* payload bytes held at once; 0, no bound */
  size_t element_bytes;     /* the most bytes one element's copy holds: its
                               key, payload, attachment, encoding schema and
                               source id; 0, the largest a session delivers */
  zext_channel_full_t full; /* ZEXT_CHANNEL_FULL_REFUSE */
  uint8_t reserved[sizeof(size_t) - 1]; /* zero */
} zext_channel_options_t;

/* Written by get_counts under SIZED STRUCTS. struct_size is followed by size_t
 * members, an even number of words, so the first uint64_t lies on 8 bytes on
 * every target and no reserved_size is held. */
typedef struct zext_channel_counts_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  size_t capacity;
  size_t held;        /* elements held now */
  size_t most_held;   /* the most held at once */
  size_t held_bytes;   /* payload bytes held now */
  size_t most_held_bytes; /* the most payload bytes held at once */
  uint64_t taken;     /* elements the callback put in */
  uint64_t refused;   /* refused for want of a place, a slot, max_bytes or
                         element_bytes */
  uint64_t dropped;   /* held ones dropped for a newer */
  uint64_t not_kept;  /* lost because their copy found no room */
  bool closed;        /* the callback has been dropped */
  uint8_t reserved[7]; /* zero */
} zext_channel_counts_t;

/* The handles of the channels of each element kind. */
typedef struct zext_owned_channel_sample_t {
  void *_channel;
} zext_owned_channel_sample_t;
typedef struct zext_loaned_channel_sample_t {
  void *_channel;
} zext_loaned_channel_sample_t;
typedef struct zext_moved_channel_sample_t {
  zext_owned_channel_sample_t _this;
} zext_moved_channel_sample_t;
typedef struct zext_owned_channel_query_t {
  void *_channel;
} zext_owned_channel_query_t;
typedef struct zext_loaned_channel_query_t {
  void *_channel;
} zext_loaned_channel_query_t;
typedef struct zext_moved_channel_query_t {
  zext_owned_channel_query_t _this;
} zext_moved_channel_query_t;
typedef struct zext_owned_channel_reply_t {
  void *_channel;
} zext_owned_channel_reply_t;
typedef struct zext_loaned_channel_reply_t {
  void *_channel;
} zext_loaned_channel_reply_t;
typedef struct zext_moved_channel_reply_t {
  zext_owned_channel_reply_t _this;
} zext_moved_channel_reply_t;

#if defined(ZEXT_FEATURE_PLACED_CHANNELS) && ZEXT_FEATURE_PLACED_CHANNELS == 1
/* Fill options with the defaults: as many places as the largest payloads
 * the build holds at once, fewer where the library's payload memory admits
 * fewer when it holds nothing else, and at least 1; refusing when full, no bound
 * in bytes, element_bytes 0 (the largest element). Written no further than its struct_size, which is kept; nothing
 * for NULL or a struct_size short of the base.
 * Requires: the placed-channels capability. */
ZEXT_API void ZEXT_CALL
zext_channel_options_default(zext_channel_options_t *options);

/* Whether the channel placed in storage is still held by its handle or its
 * callback; false for NULL. Only for storage a channel was placed in.
 * Requires: the placed-channels capability. */
ZEXT_API bool ZEXT_CALL zext_channel_storage_held(const void *storage);

/* The functions of the channels of each element kind, as the section states:
 *
 * storage_size: Z_OK; ZEXT_ERR_NULL for a NULL options or out; Z_EINVAL for a
 * capacity of 0, a full this library does not have, or a struct_size short
 * of the base; ZEXT_ERR_UNSUPPORTED for a longer struct with a member set
 * this library does not have; ZEXT_ERR_SYSTEM_OUT_OF_MEMORY for a size past
 * what an object may take. out is 0 on each error.
 *
 * new_in: the answers of storage_size, and ZEXT_ERR_NULL for a NULL callback,
 * channel or storage; Z_EINVAL for a len under the size (since revision
 * @abi-revision(short-storage-answers)); ZEXT_ERR_SYSTEM_OUT_OF_MEMORY for
 * slots the payload memory has no room for. A refused new_in takes nothing,
 * writes nothing at storage and leaves callback and channel null.
 *
 * get_counts: Z_OK; ZEXT_ERR_NULL for a NULL channel or out, or the null
 * state; Z_EINVAL for a struct_size short of the base, out then as it was.
 *
 * drop nulls the handle and drops the elements still held.
 *
 * Requires: the placed-channels capability; a query's channel also
 * Z_FEATURE_QUERYABLE, and a reply's Z_FEATURE_QUERY. */
ZEXT_API z_result_t ZEXT_CALL zext_channel_sample_storage_size(
    const zext_channel_options_t *options, size_t *out);
ZEXT_API z_result_t ZEXT_CALL zext_channel_sample_new_in(
    z_owned_closure_sample_t *callback, zext_owned_channel_sample_t *channel,
    void *storage, size_t len, const zext_channel_options_t *options);
ZEXT_API z_result_t ZEXT_CALL
zext_channel_sample_try_recv(const zext_loaned_channel_sample_t *channel,
                             z_owned_sample_t *out);
#if defined(Z_FEATURE_MULTI_THREAD) && Z_FEATURE_MULTI_THREAD == 1
ZEXT_API z_result_t ZEXT_CALL
zext_channel_sample_recv(const zext_loaned_channel_sample_t *channel,
                         z_owned_sample_t *out, const z_clock_t *deadline);
#endif
ZEXT_API z_result_t ZEXT_CALL zext_channel_sample_get_counts(
    const zext_loaned_channel_sample_t *channel, zext_channel_counts_t *out);
ZEXT_API const zext_loaned_channel_sample_t *ZEXT_CALL
zext_channel_sample_loan(const zext_owned_channel_sample_t *channel);
ZEXT_API zext_moved_channel_sample_t *ZEXT_CALL
zext_channel_sample_move(zext_owned_channel_sample_t *channel);
ZEXT_API void ZEXT_CALL
zext_channel_sample_drop(zext_moved_channel_sample_t *channel);
ZEXT_API void ZEXT_CALL
zext_internal_channel_sample_null(zext_owned_channel_sample_t *channel);
ZEXT_API bool ZEXT_CALL
zext_internal_channel_sample_check(const zext_owned_channel_sample_t *channel);

/* The same functions for a channel of queries, which a queryable's closure
 * fills: the answers above hold for each. */
#if defined(Z_FEATURE_QUERYABLE) && Z_FEATURE_QUERYABLE == 1
ZEXT_API z_result_t ZEXT_CALL zext_channel_query_storage_size(
    const zext_channel_options_t *options, size_t *out);
ZEXT_API z_result_t ZEXT_CALL zext_channel_query_new_in(
    z_owned_closure_query_t *callback, zext_owned_channel_query_t *channel,
    void *storage, size_t len, const zext_channel_options_t *options);
ZEXT_API z_result_t ZEXT_CALL
zext_channel_query_try_recv(const zext_loaned_channel_query_t *channel,
                            z_owned_query_t *out);
#if defined(Z_FEATURE_MULTI_THREAD) && Z_FEATURE_MULTI_THREAD == 1
ZEXT_API z_result_t ZEXT_CALL
zext_channel_query_recv(const zext_loaned_channel_query_t *channel,
                        z_owned_query_t *out, const z_clock_t *deadline);
#endif
ZEXT_API z_result_t ZEXT_CALL zext_channel_query_get_counts(
    const zext_loaned_channel_query_t *channel, zext_channel_counts_t *out);
ZEXT_API const zext_loaned_channel_query_t *ZEXT_CALL
zext_channel_query_loan(const zext_owned_channel_query_t *channel);
ZEXT_API zext_moved_channel_query_t *ZEXT_CALL
zext_channel_query_move(zext_owned_channel_query_t *channel);
ZEXT_API void ZEXT_CALL
zext_channel_query_drop(zext_moved_channel_query_t *channel);
ZEXT_API void ZEXT_CALL
zext_internal_channel_query_null(zext_owned_channel_query_t *channel);
ZEXT_API bool ZEXT_CALL
zext_internal_channel_query_check(const zext_owned_channel_query_t *channel);
#endif

/* The same functions for a channel of replies, which a get's closure fills:
 * the answers above hold for each. */
#if defined(Z_FEATURE_QUERY) && Z_FEATURE_QUERY == 1
ZEXT_API z_result_t ZEXT_CALL zext_channel_reply_storage_size(
    const zext_channel_options_t *options, size_t *out);
ZEXT_API z_result_t ZEXT_CALL zext_channel_reply_new_in(
    z_owned_closure_reply_t *callback, zext_owned_channel_reply_t *channel,
    void *storage, size_t len, const zext_channel_options_t *options);
ZEXT_API z_result_t ZEXT_CALL
zext_channel_reply_try_recv(const zext_loaned_channel_reply_t *channel,
                            z_owned_reply_t *out);
#if defined(Z_FEATURE_MULTI_THREAD) && Z_FEATURE_MULTI_THREAD == 1
ZEXT_API z_result_t ZEXT_CALL
zext_channel_reply_recv(const zext_loaned_channel_reply_t *channel,
                        z_owned_reply_t *out, const z_clock_t *deadline);
#endif
ZEXT_API z_result_t ZEXT_CALL zext_channel_reply_get_counts(
    const zext_loaned_channel_reply_t *channel, zext_channel_counts_t *out);
ZEXT_API const zext_loaned_channel_reply_t *ZEXT_CALL
zext_channel_reply_loan(const zext_owned_channel_reply_t *channel);
ZEXT_API zext_moved_channel_reply_t *ZEXT_CALL
zext_channel_reply_move(zext_owned_channel_reply_t *channel);
ZEXT_API void ZEXT_CALL
zext_channel_reply_drop(zext_moved_channel_reply_t *channel);
ZEXT_API void ZEXT_CALL
zext_internal_channel_reply_null(zext_owned_channel_reply_t *channel);
ZEXT_API bool ZEXT_CALL
zext_internal_channel_reply_check(const zext_owned_channel_reply_t *channel);
#endif
#endif /* ZEXT_FEATURE_PLACED_CHANNELS */

/* The numbers zext_object_pool_get_kind reports one pool by: each kind of
 * object the program holds keeps its number in every build (a number between
 * them is a kind whose objects take no slot), and the payload arena keeps 24
 * in every version. A kind a later version adds takes a number from 25 on:
 * ZEXT_OBJECT_POOL_KINDS is how many numbers this header knows, and may grow: a
 * program that walks the kinds of the library it runs on goes on until
 * zext_object_pool_get_kind answers Z_EINVAL.
 * Typed as the function's kind parameter, size_t. */
#define ZEXT_OBJECT_POOL_KIND_SESSION ((size_t)0)
#define ZEXT_OBJECT_POOL_KIND_SAMPLE ((size_t)6)
#define ZEXT_OBJECT_POOL_KIND_REPLY ((size_t)7)
#define ZEXT_OBJECT_POOL_KIND_QUERY ((size_t)8)
#define ZEXT_OBJECT_POOL_KIND_CONFIG ((size_t)10)
#define ZEXT_OBJECT_POOL_KIND_HELLO ((size_t)11)
#define ZEXT_OBJECT_POOL_KIND_KEYEXPR ((size_t)13)
#define ZEXT_OBJECT_POOL_KIND_ENCODING ((size_t)14)
#define ZEXT_OBJECT_POOL_KIND_GET ((size_t)15)
#define ZEXT_OBJECT_POOL_KIND_LIVELINESS_GET ((size_t)16)
#define ZEXT_OBJECT_POOL_KIND_ADVANCED_PUBLISHER ((size_t)20)
#define ZEXT_OBJECT_POOL_KIND_ADVANCED_SUBSCRIBER ((size_t)21)
#define ZEXT_OBJECT_POOL_KIND_WRITER ((size_t)23)
#define ZEXT_OBJECT_POOL_KIND_PAYLOAD ((size_t)24)
#define ZEXT_OBJECT_POOL_KINDS ((size_t)25)

/* The report of the pool of one kind, written by zext_object_pool_get_kind
 * (below), in the members of a size class's report. The payload arena's is
 * in bytes: slot_bytes is 1, slots and bytes the bytes reserved for it,
 * in_use and high_water the bytes its blocks hold now and at most, refused
 * the payloads it refused. */
typedef struct zext_object_pool_kind_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  size_t slot_bytes;
  size_t slots;
  size_t in_use;
  size_t high_water;
  size_t refused;
  size_t bytes;
  size_t committed_bytes; /* of bytes, the ones committed */
  size_t largest_free_bytes; /* the payload arena's largest free block; 0
                              * for every other kind */
} zext_object_pool_kind_t;

/* The pool of one kind (a ZEXT_OBJECT_POOL_KIND_*) alone, in out: the bytes
 * of one of its slots, and while pools are reserved its slots, the bytes
 * those take (bytes), those in use, the most in use at once and the objects
 * it refused. Z_OK; ZEXT_ERR_NULL for a NULL out; Z_EINVAL for a struct_size
 * short of the base or a number no kind has (a gap, or past the last);
 * ZEXT_ERR_UNSUPPORTED for a kind this build keeps no pool of (a session
 * lies in its own arena). A refusal writes nothing.
 * Requires: the object-pool capability. */
#if defined(ZEXT_FEATURE_OBJECT_POOL) && ZEXT_FEATURE_OBJECT_POOL == 1
ZEXT_API z_result_t ZEXT_CALL
zext_object_pool_get_kind(size_t kind, zext_object_pool_kind_t *out);
#endif

/* ================================================ the TLS library's memory
 *
 * In a library built with the tls-mbedtls capability (ZEXT_FEATURE_TLS_MBEDTLS
 * of the build's config: the tls/ link over Mbed TLS), the first tls/ link of
 * the process starts the TLS library on an
 * arena: by default addresses the library reserves on a host for a TLS
 * session on each link its limits admit (4 MiB at the least), whose pages are
 * the process's memory only as the sessions reach them, or the memory the
 * program placed before then. Once the library has started
 * on placed memory, the memory is the library's for the process: its
 * allocator is process-wide and what it made from it is lent for the
 * program's life. A build without the capability declares none of these
 * functions. */
#if defined(ZEXT_FEATURE_TLS_MBEDTLS) && ZEXT_FEATURE_TLS_MBEDTLS == 1

/* The bytes to hand zext_tls_memory_place, wherever they start, for links TLS
 * sessions of the process held at once, all of them in their handshake if need
 * be, in out. Count one for each tls/ or dtls/ link of each of the program's
 * sessions, so two for a link both of whose ends the process holds. The bytes
 * have room for the certificates and keys the program's configs state while
 * those are a few; a peer's chain of many certificates takes more of them than
 * the two they are reckoned with. A link the memory has no room for is refused
 * its handshake, and the others stand. Z_OK; ZEXT_ERR_NULL for a NULL out;
 * Z_EINVAL for 0 links; ZEXT_ERR_SYSTEM_OUT_OF_MEMORY for a size past the
 * address space. out is 0 on every other refusal than a NULL one.
 * Requires: the tls-mbedtls capability. Since revision
 * @abi-revision(tls-memory-storage-size). */
ZEXT_API z_result_t ZEXT_CALL zext_tls_memory_storage_size(size_t links,
                                                           size_t *out);

/* Hand the TLS library the len bytes at base for its arena, which the
 * program must not touch until zext_tls_memory_release gives them back and,
 * once the library has started on them, never again. Z_OK; ZEXT_ERR_NULL for
 * a NULL base; Z_EINVAL for a len of 0, while memory is placed (release it
 * first), or once the library has started. A refusal takes nothing. */
ZEXT_API z_result_t ZEXT_CALL zext_tls_memory_place(void *base, size_t len);

/* Give the placed memory back while the library has not started on it, so
 * that the first start takes a block of its own, or after a start the program
 * made itself, which left it unused. Z_OK; Z_EINVAL with no memory placed,
 * and once the library has started on the placed memory, which it keeps. */
ZEXT_API z_result_t ZEXT_CALL zext_tls_memory_release(void);
#endif /* ZEXT_FEATURE_TLS_MBEDTLS */

/* ================================================ a program's memory for an area of the library
 *
 * Memory the library reserves for itself, taken instead from a program that
 * says where its memory lies: an area is one such memory, and
 * zext_memory_provide states where its blocks come from. An area nothing was
 * provided for is the library's as it always was. Present only in a build
 * with the memory-provider capability.
 *
 * THE AREAS. ZEXT_MEMORY_OBJECT_POOLS: the pools the objects a program holds
 * outside a session lie in, one block, reserved by the first object or by
 * zext_object_pool_reserve, which then takes it from here and not from the
 * heap, and given back by zext_object_pool_release.
 * zext_object_pool_storage_size answers what the pools of counts take; a
 * provided reserve is told what any pools take, as bytes.
 * zext_object_pool_place names its own memory and reads nothing of this.
 * ZEXT_MEMORY_TLS: the arena of the TLS library, in a build with the
 * tls-mbedtls capability: a region whole, as zext_tls_memory_place hands it,
 * or 4 MiB of a reserve, asked when the library starts, which the first tls/
 * link makes it do. The library keeps it for the process.
 * ZEXT_MEMORY_SESSION: the block z_open takes for its session, one for each
 * open session, given back when the session is dropped (or, where a receive
 * place of its links is still lent, by that place's commit: WHAT A LOAN KEEPS
 * in transport.h), asked for anew by the next open; a session whose config names a region of its own
 * (zext_config_set_session_region) asks for none. zext_config_get_plan, in a
 * build with that capability, answers the block's bytes and alignment.
 * The drop of a session gives its block back as it returns, so it reads the
 * peer of each of its stream links to the end of its stream first: the sockets
 * lie in the block, and one let go of with input unread is reset, which takes
 * from the peer what it had not read. A peer that does not end its stream is
 * waited for as the limit LINK_CLOSE_LINGER_US says (at most 10 seconds by
 * default, whatever it still takes); one that is another session of the thread
 * that drops this one cannot end it meanwhile, so the drop takes that long.
 *
 * THE MEMORY is one of two. A region, the len bytes at base, on
 * ZEXT_MEMORY_ALIGN: one block lies in it at a time, and a block it has no
 * room for is refused as memory that ran out. Or functions: reserve, called
 * for each block the area asks, and release, called with the block when the
 * area lets go of it (NULL to leave it with the library). Both are called
 * with context last, from any thread that calls the library, and call no
 * function of it; a reserve with no memory answers NULL, and what asked for it
 * is refused with ZEXT_ERR_SYSTEM_OUT_OF_MEMORY. A block off the alignment
 * asked is released at once and counts as none.
 *
 * Since revision @abi-revision(memory-provider). */

/* An area of the library's memory (THE AREAS), and the alignment a region
 * provided for one starts on (THE MEMORY). */
typedef uint8_t zext_memory_area_t;
#define ZEXT_MEMORY_OBJECT_POOLS ((zext_memory_area_t)0)
#define ZEXT_MEMORY_TLS ((zext_memory_area_t)1)
#define ZEXT_MEMORY_SESSION ((zext_memory_area_t)2)
#define ZEXT_MEMORY_ALIGN ((size_t)16)

/* Gives bytes bytes aligned to align, a power of two, or NULL. */
typedef void *ZEXT_CALL zext_memory_reserve_fn(size_t bytes, size_t align,
                                               void *context);
/* Takes back the bytes bytes at base that a reserve gave. */
typedef void ZEXT_CALL zext_memory_release_fn(void *base, size_t bytes,
                                              void *context);

/* A region, its other members zero, or functions, base and len zero. */
typedef struct zext_memory_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  void *base;         /* the region's first byte; NULL for functions */
  size_t len;         /* the region's bytes */
  zext_memory_reserve_fn *reserve; /* gives a block; NULL for a region */
  zext_memory_release_fn *release; /* takes a block back; may be NULL */
  void *context;                   /* handed to both */
} zext_memory_t;

/* The blocks of area come from what memory states (THE MEMORY), or, with a
 * NULL memory, from the library again, and what was provided before is the
 * program's again. Z_OK; Z_EINVAL for an area with no name here, a memory
 * that states neither a region nor functions or both, a region off its
 * alignment or of no bytes, a struct_size short of the base, and, a NULL
 * memory too, while the area holds a block, of the program's memory or the
 * library's. Once the TLS library has started, the TLS area refuses every
 * memory, and a NULL one where the library started on the program's memory.
 * ZEXT_ERR_UNSUPPORTED for ZEXT_MEMORY_TLS in a build without the
 * tls-mbedtls capability, or a memory that sets a member this build lacks.
 * A refused call changes nothing. Requires: the memory-provider capability.
 * Since revision @abi-revision(memory-provider). */
#if defined(ZEXT_FEATURE_MEMORY_PROVIDER) && ZEXT_FEATURE_MEMORY_PROVIDER == 1
ZEXT_API z_result_t ZEXT_CALL
zext_memory_provide(zext_memory_area_t area, const zext_memory_t *memory);
#endif

/* ================================================ the most memory a session holds
 *
 * What a session holds at most, part by part, read off the layout its open
 * reserved by under the limits it opened with: the snapshot its open resolved
 * from the config, the limits of a document handed to
 * zext_config_apply_document included. A program reads it once its session is
 * open, to know what the limits it chose cost before the session runs.
 * Requires: session-memory. Stable.
 *
 * THE ROWS. First the session's state, then each table it keeps to a limit,
 * its keys, its links' receive buffers, transmit slots and reassembly
 * buffers, and the places of the objects the library keeps for it, the
 * session's own among them; then the machines the process holds apart from
 * any session, each counted once. A row names the limit, or the build's
 * value, that sizes it (basis; empty for a part every session has once). A
 * part's name is for a reader: a later library may name or split a part
 * another way.
 *
 * THE SUM. A library that takes a session's memory at its open takes it as
 * one block, and the session's rows add up to that block: the bytes the open
 * asked for, which the host rounds up to its pages. Two kinds of row lie
 * outside the block: the queues of the links over a program's transport,
 * where the library gives each link its own as the link opens, and the process's machines.
 *
 * COMMITTED. total_bytes is what the session has reserved and committed_bytes
 * what of it is committed now, which rises as the session uses more and never
 * falls while the session is open. The whole is committed at the open, except
 * on Windows and in a build with the commit-rows capability, where these are
 * committed as they are first used and the rest at the open: the keys past the first (KEY_ARENA_BYTES), the rows the session's
 * peers share, the receive buffers of its links past two, the replies its links
 * have not sent, the places of its advanced publishers and subscribers
 * (MAX_ADVANCED_PUBLISHERS, MAX_ADVANCED_SUBSCRIBERS) and the memory of their
 * caches (ADVANCED_CACHE_BYTES). With that capability the rows of each table
 * past the ones the open guarantees (OPEN_COMMITTED_ROWS) wait as well. Where
 * the system has no memory for the place of an advanced
 * publisher or subscriber, its declaration answers
 * ZEXT_ERR_SYSTEM_OUT_OF_MEMORY and changes nothing.
 *
 * THE BOUNDS. bounded is false for a row past the address space, and then for
 * the report, whose total_bytes is 0.
 *
 * ENFORCED. true when the build also refuses past every row's count and
 * entry size, so that total_bytes is a bound the session cannot pass.
 *
 * THE KEYS. One row holds every key of the session, those its peers declare
 * among them (KEY_ARENA_BYTES). It bounds how many subscribers, queryables and
 * liveliness tokens of its peers a session knows beside the limits that count
 * them (MAX_REMOTE_DECLS, SESSION_MAX_REMOTE_DECLS): one whose key finds no
 * room is not held, which the library's log tells and, of a subscriber or a
 * queryable, a declaration listener (ZEXT_DECLARATION_LOST). Where
 * the peers' keys fill it, a declaration of the program's own on another key is
 * refused, ZEXT_ERR_SYSTEM_OUT_OF_MEMORY.
 *
 * What the library makes beside the tables (its threads, the closures'
 * captures) is sized by no limit and is outside the rows, as are the objects
 * behind the handles a program holds, whose pools zext_object_pool_get_kind reports. */

/* The report of what a session holds, written by zext_session_get_memory:
 * the bytes of its rows, how many rows there are, whether every row is
 * bounded and enforced, and how many of the bytes are committed. */
typedef struct zext_session_memory_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  size_t total_bytes; /* the sum of the rows; 0 when bounded is false */
  size_t committed_bytes; /* of total_bytes, the ones committed */
  size_t rows;        /* rows zext_session_get_memory_row reports */
  bool bounded;       /* true when every row is: total_bytes is then the
                         most */
  bool enforced;      /* true when the build refuses past every row as well */
  uint8_t reserved[sizeof(size_t) - 2]; /* zero */
} zext_session_memory_t;

/* One row of that report, written by zext_session_get_memory_row: what holds
 * the bytes, the limit or build value that sizes it, and its count and
 * bytes. */
typedef struct zext_session_memory_row_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  const char *part;   /* what holds the bytes; static */
  const char *basis;  /* the limit or build value that sizes it; static */
  size_t count;       /* items; 0 when bounded is false */
  size_t entry_bytes; /* the bytes of one item */
  size_t total_bytes; /* count * entry_bytes; 0 when bounded is false */
  bool bounded;       /* true when the row has a count */
  bool enforced;      /* true when the build refuses past it */
  uint8_t reserved[sizeof(size_t) - 2]; /* zero */
} zext_session_memory_row_t;

/* The most session holds, in out. A closed session reports what it held
 * while open. Z_OK; ZEXT_ERR_NULL for a NULL out or a NULL session; Z_EINVAL
 * for a struct_size short of the base, nothing written then.
 * Requires: the session-memory capability. */
#if defined(ZEXT_FEATURE_SESSION_MEMORY) && ZEXT_FEATURE_SESSION_MEMORY == 1
ZEXT_API z_result_t ZEXT_CALL
zext_session_get_memory(const z_loaned_session_t *session,
                        zext_session_memory_t *out);

/* Row index of what session holds, in out, rows counted from 0 in the order
 * zext_session_get_memory sums them. Z_OK; ZEXT_ERR_NULL for a NULL out or a
 * NULL session; Z_EINVAL for an index past the last row, out then as it was,
 * and for a struct_size short of the base, nothing written then.
 * Requires: the session-memory capability. */
ZEXT_API z_result_t ZEXT_CALL
zext_session_get_memory_row(const z_loaned_session_t *session, size_t index,
                            zext_session_memory_row_t *out);
#endif

/* ================================================ an advanced publisher's history
 *
 * An advanced publisher's cache keeps whole samples (key, payload, encoding,
 * attachment, timestamp, source info, kind) and answers zenoh's cache
 * queries with them on the reply QoS of its cache options. By default it
 * keeps them in its session's cache memory: ADVANCED_CACHE_BYTES and, once
 * those are full, the bytes of each place the session has for an advanced
 * subscriber while none is declared in it. With no subscriber the caches of a
 * session so keep up to ADVANCED_CACHE_BYTES + MAX_ADVANCED_SUBSCRIBERS *
 * ADVANCED_SUBSCRIBER_PENDING_BYTES together, as their max_samples ask for.
 * Places that touch are borrowed as one, so a sample longer than one place's
 * bytes is kept across as many as it takes, or in the caches' own bytes, and
 * is sent and not kept where neither has a run so long. The memory is
 * reserved at the open and taken from the system as samples first reach it,
 * and what was taken is given back when the session closes, not before. The
 * caches share what there is evenly: a cache may keep more than its share
 * (the bytes, over as many caches as are declared) while the memory has room,
 * and where it has none the cache that is furthest past its share lets its
 * oldest samples go. A subscriber's declaration takes its place's bytes back:
 * the samples in them move to where the rest has room, made the same way, and
 * a put under way there that the rest has no room for goes out unkept. A
 * cache within its share loses no sample to another's put or to a
 * declaration. Where the free room lies in pieces a put moves no more samples
 * to join them than its own length asks, so it takes no longer as more are
 * kept: past that its cache lets its own oldest go, or the put is sent and not
 * kept. For a declaration the cache that keeps the most may let its oldest go,
 * where it holds more than seven eighths of its share. A sample longer than its
 * cache's share, while the others are within theirs, is sent and not kept, and
 * the log is told. The
 * room of a put still under way is counted in no cache's share until it ends.
 * A program can lend a cache bytes of its own instead, sized for that
 * publisher's depth, and choose what a full cache does with a new sample.
 * It can also set the clock one session's history stamps are read
 * from. An advanced subscriber holds the samples its recovery and its history
 * wait for in a span the library keeps for each subscriber
 * (ADVANCED_SUBSCRIBER_PENDING_BYTES); a program can lend one subscriber
 * bytes of its own for them instead, sized for that subscriber, with the same
 * choice of what full bytes do with a new sample. Stable, in a
 * library built with the advanced capability; the functions
 * that take lent bytes are present only in a build with the
 * advanced-lent-storage capability too, off by default as zenoh-pico has no
 * such function. Their types stand in every build, so every program compiles
 * by one layout.
 *
 * THE LAST SAMPLE. A subscriber learns that a sample was lost from what comes
 * after it: turn on the publisher's heartbeat (sample_miss_detection) and the
 * subscriber's last_sample_miss_detection, or the last sample a publisher
 * puts may be lost untold. Since revision @abi-revision(heartbeat-on-room) a
 * heartbeat a link had no room for is sent on it as soon as it has, the
 * publishers in turn, and a sporadic one counts as sent once each link took
 * it. A group, and every link in a library built without queryables, is told
 * again at the heartbeat's period alone. A heartbeat goes behind what its link
 * still holds to write, so on a link that never rests it waits while samples
 * are put there, whose own numbers tell a loss before them.
 *
 * LENT BYTES. A program lends them in the storage member of the options it
 * hands zext_declare_advanced_publisher or zext_declare_advanced_subscriber.
 * storage.bytes NULL lends nothing: the publisher keeps its samples in its
 * session's cache memory and the subscriber in the library's span, as
 * zenoh-pico's functions do, and every other member of storage is then zero.
 * Lent bytes may start at any address since revision
 * @abi-revision(storages-anywhere), and len is at least what
 * zext_history_storage_size answers for one sample of no bytes (a
 * subscriber's, zext_advanced_subscriber_storage_size); for n samples of b
 * bytes each, ask the function for (n, b): a publisher's sample counts its
 * payload, encoding schema and attachment, a subscriber's its key too. Of
 * more than 2 GiB the first 2 GiB hold the samples, which the log tells. The
 * library zeroes them and owns them from the function's call until it calls
 * release(bytes, release_context), once, on every path once the options
 * were read: before the function returns when it refuses, and during the
 * publisher's or the subscriber's undeclare otherwise, after any answer or
 * hand-out still reading them finished. release may be NULL. Options the
 * library refuses for their struct_size are not read, and their bytes not
 * released.
 *
 * OVERFLOW. ZEXT_HISTORY_EVICT_OLDEST lets the oldest samples go for a new
 * one, past max_samples or the bytes. ZEXT_HISTORY_REFUSE_NEW keeps every
 * sample it holds: a put or delete it could keep only by letting one go
 * (max_samples kept, or its bytes full) is refused before anything is sent
 * or numbered, with ZEXT_ERR_SYSTEM_OUT_OF_MEMORY. So is one that finds the
 * free bytes in more pieces than one put joins; they are joined further for
 * the next. */
typedef uint8_t zext_history_overflow_t;
#define ZEXT_HISTORY_EVICT_OLDEST ((zext_history_overflow_t)0) /* a full cache
                                                         lets its oldest go */
#define ZEXT_HISTORY_REFUSE_NEW ((zext_history_overflow_t)1) /* a full cache
                                                    refuses the new sample */
/* What a history lies on in lent bytes. No longer asked of their first. */
#define ZEXT_HISTORY_STORAGE_ALIGN ((size_t)8)

/* Gives lent bytes back: called once with the bytes and the context the
 * program named, the context last. */
typedef void ZEXT_CALL zext_history_release_fn(void *bytes, void *context);

/* Bytes a program lends a history, and how they come back: a bundle of the
 * advanced options, with no struct_size of its own. 40 bytes on a 64-bit
 * target, 20 on a 32-bit one, and stays so: it lies inside both options, so a
 * later member takes reserved bytes or is one of theirs. */
typedef struct zext_history_storage_t {
  void *bytes; /* the first byte, at any address; NULL: none */
  size_t len;  /* how many bytes */
  zext_history_release_fn *release; /* gives the bytes back; may be NULL */
  void *release_context;            /* handed to release */
  zext_history_overflow_t overflow; /* ZEXT_HISTORY_EVICT_OLDEST or
                                       ZEXT_HISTORY_REFUSE_NEW */
  uint8_t reserved[sizeof(size_t) - 1]; /* zero */
} zext_history_storage_t;

/* What zext_declare_advanced_publisher adds to ze_declare_advanced_publisher,
 * sized by the program (SIZED STRUCTS, in zext.h); written by
 * zext_advanced_publisher_options_default. */
typedef struct zext_advanced_publisher_options_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  zext_history_storage_t storage; /* bytes NULL: the session's cache memory */
  uint32_t link_history_ms; /* above 0: each link that comes up after the
                               declaration takes none of the publisher's
                               puts until its cache has answered a query
                               that came over it, or this many ms have
                               passed (link-history-gate), a link to the
                               same node that stands already taking each
                               of them; 0: no link is gated */
#if SIZE_MAX > 0xFFFFFFFFu
  uint8_t reserved[4]; /* zero */
#endif
} zext_advanced_publisher_options_t;

/* What zext_declare_advanced_subscriber adds to
 * ze_declare_advanced_subscriber, sized as the publisher's. */
typedef struct zext_advanced_subscriber_options_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  zext_history_storage_t storage; /* bytes NULL: the library's span */
  bool link_history; /* true: each link that comes up after the declaration
                        has the history of its far node asked of that node
                        alone, and its live samples are held until that
                        history is in (link-history-gate) */
  uint8_t reserved[sizeof(size_t) - 1]; /* zero */
} zext_advanced_subscriber_options_t;

/* What an advanced subscriber lost that no miss listener was told of yet, as
 * zext_advanced_subscriber_get_losses writes it. */
typedef struct zext_advanced_subscriber_losses_t {
  size_t struct_size;    /* sizeof this struct, set by the program */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  uint64_t unattributed; /* samples of no source lost since the subscriber
                            was declared, and of holes no miss listener was
                            told of yet, and one for each history that came
                            short with nothing to tell how many it left out;
                            saturates */
} zext_advanced_subscriber_losses_t;

#if defined(Z_FEATURE_ADVANCED_PUBLICATION) && \
    Z_FEATURE_ADVANCED_PUBLICATION == 1
#if defined(ZEXT_FEATURE_ADVANCED_LENT_STORAGE) && \
    ZEXT_FEATURE_ADVANCED_LENT_STORAGE == 1
/* The bytes a history of samples samples (one at least) takes when each
 * sample's payload, encoding schema and attachment take at most sample_bytes
 * together (the key is not kept: every sample is on the publisher's key), in
 * out; the return value is the status alone. Z_OK; ZEXT_ERR_NULL for a NULL
 * out; ZEXT_ERR_SYSTEM_OUT_OF_MEMORY for a size past the address space, out
 * then 0. Requires: the advanced-lent-storage capability and
 * Z_FEATURE_ADVANCED_PUBLICATION. */
ZEXT_API z_result_t ZEXT_CALL zext_history_storage_size(size_t samples,
                                                        size_t sample_bytes,
                                                        size_t *out);

/* Fill options with the defaults: no lent bytes. Written no further than its
 * struct_size, which is kept; nothing for NULL or a struct_size short of the
 * base. Requires: the advanced-lent-storage capability and
 * Z_FEATURE_ADVANCED_PUBLICATION. */
ZEXT_API void ZEXT_CALL zext_advanced_publisher_options_default(
    zext_advanced_publisher_options_t *options);

/* ze_declare_advanced_publisher, whose cache keeps its samples in the bytes
 * ext's storage lends, when it lends any. options must then enable the
 * cache; its max_samples bounds the samples kept as the bytes do. ext NULL,
 * or one that lends no bytes, is ze_declare_advanced_publisher.
 *
 * Z_OK; what ze_declare_advanced_publisher answers; Z_EINVAL for an ext
 * whose struct_size is short of the base, a storage with no bytes and
 * another member set, an unknown overflow, too few bytes, or options with no
 * cache, lent bytes or a link_history_ms; ZEXT_ERR_UNSUPPORTED for a longer
 * ext with a member this
 * build lacks, a reserved byte set, or a gate the library keeps
 * none of; ZEXT_ERR_SYSTEM_OUT_OF_MEMORY for a gate past the
 * session's table of gated publishers. publisher is null on every path that
 * declares nothing. The links that stand at the declaration are not gated;
 * while the cache answers a gated link's query that link stays closed past
 * the wait.
 * Requires: the advanced-lent-storage capability and
 * Z_FEATURE_ADVANCED_PUBLICATION. */
ZEXT_API z_result_t ZEXT_CALL zext_declare_advanced_publisher(
    const z_loaned_session_t *session,
    ze_owned_advanced_publisher_t *publisher,
    const z_loaned_keyexpr_t *keyexpr,
    const ze_advanced_publisher_options_t *options,
    const zext_advanced_publisher_options_t *ext);
#endif /* ZEXT_FEATURE_ADVANCED_LENT_STORAGE */

/* Set the clock the advanced publishers of session stamp their samples'
 * times from, in place of the session's own clock: every put and delete of
 * every advanced publisher of the session, declared before or after. A NULL
 * read gives the stamps back to the session's clock. The session's times
 * still never go back: a clock behind the last time it gave is stamped past
 * it. While read answers anything but Z_OK, a put or delete is refused with
 * ZEXT_ERR_TIMESTAMP_GENERATION_FAILED and nothing is sent. The clock is the
 * program's choice, so a trusted-only policy (zext_clock_report) does not
 * hold it back. read is called from whichever thread puts, with context
 * last.
 *
 * The library takes read, drop and context as one closure on every path. drop,
 * which may be NULL, runs once with context, after the last read has returned:
 * when another clock takes its place, when it is cleared, when the session
 * closes, and before this returns when it sets no clock. It runs with no lock
 * of the library held, on the thread that let go of the clock or that returned
 * from its last read; read, drop and context stay valid until it has run. This
 * waits for no read, so a clock may be replaced or cleared from inside its
 * own.
 *
 * Z_OK; ZEXT_ERR_NULL for a NULL session. drop since revision
 * @abi-revision(history-clock-closure).
 * Requires: Z_FEATURE_ADVANCED_PUBLICATION. */
ZEXT_API z_result_t ZEXT_CALL
zext_session_set_history_clock(const z_loaned_session_t *session,
                               zext_clock_read_fn *read,
                               z_closure_drop_callback_t drop, void *context);
#endif

#if defined(Z_FEATURE_ADVANCED_SUBSCRIPTION) && \
    Z_FEATURE_ADVANCED_SUBSCRIPTION == 1
#if defined(ZEXT_FEATURE_ADVANCED_LENT_STORAGE) && \
    ZEXT_FEATURE_ADVANCED_LENT_STORAGE == 1
/* The bytes an advanced subscriber's hold-back takes to hold samples samples
 * (one at least) whose key, payload, encoding schema and attachment take at
 * most sample_bytes together, with the queue of what it stages to hand on,
 * in out; the return value is the status alone. Z_OK; ZEXT_ERR_NULL for a
 * NULL out; ZEXT_ERR_SYSTEM_OUT_OF_MEMORY for a size past the address space,
 * out then 0. Requires: the advanced-lent-storage capability and
 * Z_FEATURE_ADVANCED_SUBSCRIPTION. */
ZEXT_API z_result_t ZEXT_CALL zext_advanced_subscriber_storage_size(
    size_t samples, size_t sample_bytes, size_t *out);

/* Fill options with the defaults: no lent bytes, as
 * zext_advanced_publisher_options_default does.
 * Requires: the advanced-lent-storage capability and
 * Z_FEATURE_ADVANCED_SUBSCRIPTION. */
ZEXT_API void ZEXT_CALL zext_advanced_subscriber_options_default(
    zext_advanced_subscriber_options_t *options);

/* ze_declare_advanced_subscriber, which holds the samples its recovery and
 * its history wait for in the bytes ext's storage lends, when it lends any,
 * and the queue of what it stages to hand on beside them. ext NULL, or one
 * that lends no bytes, is ze_declare_advanced_subscriber. A sample the bytes
 * have no room for, under ZEXT_HISTORY_EVICT_OLDEST, gives up the oldest
 * wait: the hole that the source holding the most waits on is told to the miss
 * listeners and what follows it is delivered, in order, until there is room.
 * A source whose history is still on its way gives up its newest samples
 * instead, but for the last, so none of the history is left behind. Under
 * ZEXT_HISTORY_REFUSE_NEW it is neither held nor delivered and what is held
 * stays. Under either, what a sequenced source let go of or was refused while
 * it waited is asked of its publisher's cache as the wait ends, with recovery
 * on or off, and again as long as more went meanwhile: only what that cache
 * has no more is told to the miss listeners. Under either, a timestamped source, which is
 * every publisher of its node that numbers nothing, delivers what its
 * history's answers bring as they come once the bytes are full: each
 * publisher's in order, though no longer in one order of time across them.
 * Its live samples wait for the last answer; one let go of for the room is
 * asked for again as the wait ends, from its time on, and what no answer brings
 * back is lost, and counted (zext_advanced_subscriber_get_losses). The
 * history's max_samples bounds what each cache gives of such a source, not
 * what is held of it meanwhile.
 *
 * WHERE NO ANSWER COMES. All that is of a history that began to come. Where the
 * bytes are full and no sample of it came, the subscriber waits for it no
 * more, under either: what it holds is delivered in order and each live sample
 * after it as it comes, none of them lost, as live samples have no end and a
 * history is no longer than its cache is deep. That history is lost, and that
 * cache is asked nothing more for want of room. A sample of it that comes
 * after all is not delivered: a sequenced source's is told to the miss
 * listeners, any other is counted (zext_advanced_subscriber_get_losses), and
 * where its query ends with none, by query_timeout_ms, the history counts one.
 * So does a program that keeps the query past that much of live samples, or a
 * link with that much queued ahead of the answer. The bytes that set how much
 * is waited for are storage's len, and where the program lends none the
 * build's ADVANCED_SUBSCRIBER_PENDING_BYTES. Since revision
 * @abi-revision(history-let-go-for-live).
 *
 * The queries of an advanced subscriber end once nothing of an answer came for
 * query_timeout_ms: a history or a recovery that goes on coming is heard whole,
 * however long it takes, one answer of it that takes longer than that among
 * them, but for one that keeps live samples waiting. What came of an answer is
 * read before the rest of it on a stream. An answer may come behind what its
 * peer sent before it, a long live sample say: while a stream goes on bringing
 * parts of that, a query waits up to ten times query_timeout_ms from its last
 * answer. So a cache that never answers, beside live samples a slow link takes
 * long over, keeps those samples that long and no longer. A message that comes
 * whole at once has no part, as none over UDP has: where an answer is late behind
 * such ones alone, the query ends by query_timeout_ms. Over TLS what came is seen
 * a record at a time, and over a serial line a frame at a time. That a part
 * counts is since revision @abi-revision(part-of-an-answer-counts). Where the
 * history of a source that is not sequenced takes longer than ten times
 * query_timeout_ms, the live samples are delivered first. That time begins anew
 * as the history is asked for again, where an answer before brought a sample of
 * it older than the live ones, since revision
 * @abi-revision(history-in-parts-heard-first). One answer that takes longer is
 * waited for no longer though it goes on, as nothing tells that it has an end: a
 * program whose caches are that slow sets a longer query_timeout_ms. The history of a
 * sequenced source is waited for as long as its samples come, each new one
 * beginning that time anew; where none comes for ten times query_timeout_ms
 * while the query goes on, for the answers of other publishers say, its live
 * samples are delivered first too. Either ten times is no less than that, and at
 * the most a quarter of query_timeout_ms more, as the library tells the time in
 * parts of it. The time is looked at as an answer comes, and
 * what is held of the publisher is then delivered in order, a hole told. What is
 * late of the history is not delivered: a sequenced source's is told to the miss
 * listeners, any other is counted (zext_advanced_subscriber_get_losses), and a
 * history none of which came by then counts one, as does one of a source that
 * is not sequenced each answer to which lost something at one place. That there
 * is an end is since revision @abi-revision(history-wait-bounded). One its
 * link was cut from is asked for again of the next node that comes, and a history
 * with an error among its replies, one of them longer than the longest message
 * the session takes, or on whose link or in whose group a message was lost, at
 * once, for as long as the answers bring a new sample. The timeout
 * of z_get stays the time of the whole query. Since revision
 * @abi-revision(history-past-its-time).
 *
 * WHAT IS BEFORE A FIRST SAMPLE. A publisher that numbers its samples begins
 * with zero. So where the cache of one that came late had nothing as it was
 * asked, and the first live sample of it has another number, those before that
 * one were put since and lost on the way. A subscriber with recovery asks for
 * them once, and the sample waits for the answer: about one round trip where
 * the cache answers, and query_timeout_ms where it says nothing, which counts
 * one. Nothing is counted where the cache has none of them. A query for what is
 * before the first sample of a sequenced source, this one or another, asks for
 * nothing older than the max_age_ms of the history, where there is one: that
 * the history brought nothing may be because all there is is older. Here this
 * library asks otherwise than zenoh and zenoh-pico, whose such query names no
 * age. Since revision @abi-revision(first-sample-past-zero-asks).
 *
 * A VALUE AHEAD OF ITS PUBLISHER'S TOKEN. With detect_late_publishers a live
 * sample may come before the token that tells of its publisher, where that came
 * back say, or has just come. While the node it came from may still tell of what
 * it declared, the sample waits for that node's history, which is asked for at
 * once and not again as the token comes: about one round trip where the node
 * keeps no cache, and query_timeout_ms only where it says nothing. A sample
 * that came over another link waits for none of it. Since revision
 * @abi-revision(value-ahead-of-its-token). A node whose samples are ordered by
 * time is asked so once of each link it comes over, and of a group once each
 * time it comes to be a member or begins anew, had it a token before or not,
 * since revision @abi-revision(stamped-value-ahead-of-its-token): before, only
 * where none of them was heard until then. Every publisher of this library
 * tells a link its token before any value. A publisher whose samples are ordered by time, each
 * stamped by another session than its own, is known by its link alone. So one
 * that hands on, through a router, values with the time they came with has no
 * older ones delivered once a later value of that time's session was. Those its
 * cache answers with that are older than the first one delivered of that session
 * are counted, each once (zext_advanced_subscriber_get_losses); fewer of them
 * where the bytes it holds samples back in ran full since. Those past that one
 * are not, as no time tells a sample that was lost from one that was delivered:
 * such a loss goes untold. Its samples are heard whole where it numbers them
 * (sample_miss_detection), or is linked to the subscriber's session with no
 * router between.
 *
 * With link_history, each link that comes up after the declaration has the
 * history of the node at its far end asked of that node alone, and the live
 * samples that link carries are held until that history is in and handed on
 * after it, in the bytes and by the rules above: none is dropped for the link's
 * sake. What the links whose history is in carry does not wait for another's,
 * and of a publisher with numbers the next one waits for nothing. A second link
 * to a node another reaches has the history asked again, for what the first may
 * have lost unseen. The links that stand at the declaration, and one that comes
 * up during it, are asked by the history's own get alone. That the samples are
 * held and not dropped is since revision
 * @abi-revision(link-history-holds-live).
 *
 * Z_OK; what ze_declare_advanced_subscriber answers; Z_EINVAL for an ext
 * whose struct_size is short of the base, a storage with no bytes and
 * another member set, an unknown overflow, too few bytes, or link_history
 * with options that ask no history; ZEXT_ERR_UNSUPPORTED for a longer ext
 * with a member this build
 * lacks, a reserved byte set, or link_history in a build without
 * link-history-gate. The callback is consumed on every path, a NULL
 * subscriber's too.
 * Requires: the advanced-lent-storage capability and
 * Z_FEATURE_ADVANCED_SUBSCRIPTION. */
ZEXT_API z_result_t ZEXT_CALL zext_declare_advanced_subscriber(
    const z_loaned_session_t *session,
    ze_owned_advanced_subscriber_t *subscriber,
    const z_loaned_keyexpr_t *keyexpr, z_moved_closure_sample_t *callback,
    ze_advanced_subscriber_options_t *options,
    const zext_advanced_subscriber_options_t *ext);
#endif /* ZEXT_FEATURE_ADVANCED_LENT_STORAGE */

/* The samples sub lost that no miss listener was told of yet: a sample of no
 * source (a timestamped publisher's, or one with neither a sequence number
 * nor a time) that it had no room to hold back and no cache gave again, or
 * that could no longer be handed on, and each sample of a sequenced source's hole
 * met while no miss listener stood, as one met before the declaration of sub
 * returned. A miss listener is told a hole by its source, which the former
 * have none of, so they stay counted. The latter are told to the first
 * listener declared after, one miss a source, before its declaration
 * returns, and are then counted here no more.
 *
 * A history that came short counts one: no new sample of it came for the
 * whole of query_timeout_ms, its end unheard, or a link that carried it went
 * and none came to ask over. It is one history of sub that counts, not one of
 * its queries: where sub asked every cache and one it came to know, and
 * neither ended, it counts one. Where the publishers number their samples and
 * those numbers tell all that is missing, the miss listeners are told it and
 * this counts none. One the subscriber waited for no more, its bytes full
 * (WHERE NO ANSWER COMES, zext_declare_advanced_subscriber), counts each
 * sample of no source that came after, once however many answers bring it. A
 * history asked for later (of a publisher that comes late, of a link that is
 * back) that comes short too is another, and counts one more. Of publishers
 * that number nothing, one that came whole in parts, each answer having lost
 * some to a link that may lose messages, counts none, as the answers tell
 * where each did. Where its bytes filled meanwhile, several queries of sub
 * were out, the last of its queries lost some again and brought nothing new, or
 * a group with more than 16 members carried the answers of several publishers,
 * the count is an estimate upward: it may count one for a history that came
 * whole. It counts none for one that did not only where the 64 bits by which a
 * query asked again names a sample are another's too, one in 2^64.
 *
 * Z_OK and the count; ZEXT_ERR_NULL for a NULL out or sub; Z_EINVAL for a
 * struct_size short of the base. A refusal writes nothing.
 * Requires: Z_FEATURE_ADVANCED_SUBSCRIPTION. */
ZEXT_API z_result_t ZEXT_CALL zext_advanced_subscriber_get_losses(
    const ze_loaned_advanced_subscriber_t *sub,
    zext_advanced_subscriber_losses_t *out);
#endif

/* ================================================ a session's region
 *
 * A session reserves all its memory at z_open: one
 * arena laid out by the bounds the session opens under. On a host the arena is
 * the system's fresh pages: z_open takes its whole address space and every
 * bound, and no address is taken after it. On Windows it takes the commit
 * charge too, but for the parts committed as they are first used (COMMITTED,
 * above).
 * A page becomes resident only when the session first writes it, so the
 * resident set grows with the rows in use, up to the reservation, and a bound
 * the session never reaches costs no resident memory. On Linux a first write
 * may meet no free memory where the reservation did not refuse; a program that
 * needs the whole guarantee at the open hands a region of its own (below).
 *
 * In a library built with the object-pool-region capability, a config may
 * name a region of the program's memory that the session opened from it
 * reserves its arena in, in place of the build's memory. The region may
 * start at any address since revision @abi-revision(storages-anywhere) and
 * hold anything: the library reads none of it before an open takes it. While
 * an open or a session holds the region, the library's record of it lies at
 * its start and the arena after that; what the alignment of the record skips
 * is neither read nor written. The region is the session's from the open until
 * the session and every entity of it are dropped, and that drop waits for the
 * peers of its links as one of a provided block does (ZEXT_MEMORY_SESSION
 * above). One open at a time holds a byte: an open over a region that shares
 * one with a region another open or a session holds is refused. An open whose
 * arena does not fit is refused with Z_EINVAL before anything is bound or
 * dialled, the bytes it lacked told as every short storage's are (STORAGE
 * OF THE PROGRAM'S, zext.h). zext_config_get_session_region_size answers what
 * a config's session takes. */

/* What is held of a region, written by zext_session_region_get_state. */
typedef struct zext_session_region_state_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  size_t held_bytes;  /* what an open under way or a session holds of the region
                         now, the library's record included; 0: the program's */
} zext_session_region_state_t;

/* The session opened from config reserves its arena in the len bytes at
 * base. A second call replaces the first. Z_OK; ZEXT_ERR_NULL for a NULL
 * config or base; Z_EINVAL for a len the library's record may fill;
 * ZEXT_ERR_UNSUPPORTED where the sessions lie in no region the program places.
 * z_open over a region that shares a byte with one held, or too short for the
 * arena, answers Z_EINVAL, since revision
 * @abi-revision(short-storage-answers). Requires: the object-pool-region
 * capability. */
#if defined(ZEXT_FEATURE_OBJECT_POOL_REGION) && ZEXT_FEATURE_OBJECT_POOL_REGION == 1
ZEXT_API z_result_t ZEXT_CALL zext_config_set_session_region(
    z_loaned_config_t *config, void *base, size_t len);

/* The bytes of a region that holds the session z_open opens from config,
 * wherever the region starts, the library's record included, in out: the len to hand
 * zext_config_set_session_region. Ask once everything else of the config is
 * stated: what is stated after may take more. The config is read as z_open
 * reads it, and is neither consumed nor changed; nothing is opened, bound,
 * joined or dialled. Z_OK; ZEXT_ERR_NULL for a NULL argument; the code z_open
 * answers for a config it refuses, but for one refused because the pools of
 * the library's objects are too small for what it states, which this does not
 * judge; ZEXT_ERR_SYSTEM_OUT_OF_MEMORY for a size past what an object may
 * take. out is 0 on every refusal but a NULL out's.
 * Requires: the object-pool-region capability. Since revision
 * @abi-revision(session-region-size). */
ZEXT_API z_result_t ZEXT_CALL zext_config_get_session_region_size(
    const z_loaned_config_t *config, size_t *out);

/* What is held of the region base lies in, in out; 0 bytes for memory no open
 * and no session holds, whatever lies there: base is not read. Z_OK;
 * ZEXT_ERR_NULL for a NULL argument; Z_EINVAL for a struct_size short of the
 * base. A refusal writes nothing.
 * Requires: the object-pool-region capability. */
ZEXT_API z_result_t ZEXT_CALL zext_session_region_get_state(
    const void *base, zext_session_region_state_t *out);
#endif

/* ================================================ a scout's window in the program's memory
 *
 * A scout's window, the buffer it reads each datagram into, lies in memory
 * lent for the call alone: z_scout lays it in its own frame, and
 * zext_scout_in in storage the program lends. Each Hello is handed to the
 * callback from there before the next datagram is read, so a scout tells of
 * every node that answers and no count bounds them. The library keeps no window of its own, so no image carries a
 * scout's memory past a scout, and two scouts, on two threads or one asked
 * from inside another's callback, each over memory of its own, wait for
 * nothing. Present only in a build with the scout-storage capability and
 * Z_FEATURE_SCOUTING.
 *
 * zext_scout_storage_size answers, in out, the bytes a scout of config takes:
 * Z_OK; ZEXT_ERR_NULL for a NULL config or out, with 0 in out.
 * The config is read, not consumed. Ask the size at run time: the window is
 * the library's, and a later library may lay it out otherwise.
 *
 * zext_scout_in is z_scout with the window laid in the len bytes at storage,
 * any address, that the program lends for the call: when it returns, nothing
 * of the scout is held and the storage is the program's again. It answers as
 * z_scout does, and ZEXT_ERR_NULL for a NULL storage and Z_EINVAL (since
 * revision @abi-revision(short-storage-answers)) for a len under what
 * zext_scout_storage_size answers for config, each before anything is sent or
 * written at storage; config and callback are consumed as z_scout consumes them.
 *
 * Requires: the scout-storage capability and Z_FEATURE_SCOUTING. Since
 * revision @abi-revision(scout-storage), storage at any address since
 * @abi-revision(storages-anywhere). */
#if defined(ZEXT_FEATURE_SCOUT_STORAGE) && ZEXT_FEATURE_SCOUT_STORAGE == 1 && \
    defined(Z_FEATURE_SCOUTING) && Z_FEATURE_SCOUTING == 1
ZEXT_API z_result_t ZEXT_CALL zext_scout_storage_size(
    const z_loaned_config_t *config, size_t *out);
ZEXT_API z_result_t ZEXT_CALL zext_scout_in(z_moved_config_t *config,
                                            z_moved_closure_hello_t *callback,
                                            const z_scout_options_t *options,
                                            void *storage, size_t len);
#endif /* ZEXT_FEATURE_SCOUT_STORAGE */

/* ================================================ what an open of a config takes
 *
 * z_open takes the memory of its session in one block, laid out by its config
 * and the limits of the build. zext_config_get_plan states that block, and
 * each limit that refuses the open, before anything is opened: the library
 * runs the open's own path as far as the block and no further, so the plan is
 * the open's answer and not a second reckoning of it. Present only in a build
 * with the config-plan capability.
 *
 * What a program lends apart from a session is stated by the function of each:
 * zext_object_pool_storage_size, zext_history_storage_size, zext_scout_storage_size and their like.
 *
 * Since revision @abi-revision(config-plan). */

/* The violations a plan holds the words of, and the bytes of a limit's id: both
 * the same in this major. */
#define ZEXT_CONFIG_PLAN_VIOLATIONS ((size_t)10)
#define ZEXT_LIMIT_ID_BYTES ((size_t)48)

/* A limit that refuses the open of a config. Its size and the two numbers
 * above are fixed with this header, as a plan holds an array of it: what more
 * is to be said takes a member at the end of zext_config_plan_t. */
typedef struct zext_limit_violation_t {
  size_t stated;                   /* what the config states */
  size_t bound;                    /* the most that is held */
  char limit[ZEXT_LIMIT_ID_BYTES]; /* its id, MAX_FACES or the like, and NUL */
} zext_limit_violation_t;

/* What an open of a config takes, written by zext_config_get_plan. */
typedef struct zext_config_plan_t {
  size_t struct_size;       /* sizeof this struct, set by the program */
  size_t session_bytes;     /* the block the open asks for its session; 0 where
                               a limit refuses it one */
  size_t session_align;     /* the alignment it asks the block on */
  size_t region_bytes;      /* the len of a region that holds the session
                               wherever it starts
                               (zext_config_set_session_region), the
                               library's record included; 0 in a build without the
                               object-pool-region capability */
  size_t region_align;      /* what the session lies on in the region, whose
                               base need not be on it */
  size_t object_pool_bytes; /* what the pools of the library's objects take,
                               as they stand reserved */
  size_t violations;        /* the limits that refuse the open; the first
                               ZEXT_CONFIG_PLAN_VIOLATIONS of them below */
  zext_limit_violation_t violation[ZEXT_CONFIG_PLAN_VIOLATIONS];
} zext_config_plan_t;

/* What an open of config takes of the program's memory, and each limit that
 * refuses it, in out. The config is read as z_open reads it, and is neither
 * consumed nor changed; nothing is opened, bound, joined or dialled, and a
 * region the config names is left as it is. Z_OK with the plan, also where a
 * limit refuses the open (violations is then not 0); ZEXT_ERR_NULL for a NULL
 * argument; Z_EINVAL for a struct_size short of the base; the code z_open
 * answers for a config it refuses for anything else. A refusal writes
 * nothing. Requires: the config-plan capability. Since revision
 * @abi-revision(config-plan). */
#if defined(ZEXT_FEATURE_CONFIG_PLAN) && ZEXT_FEATURE_CONFIG_PLAN == 1
ZEXT_API z_result_t ZEXT_CALL zext_config_get_plan(
    const z_loaned_config_t *config, zext_config_plan_t *out);
#endif

/* ================================================ pointer types of the functions */

typedef z_result_t (ZEXT_CALL *zext_pfn_object_pool_storage_size_t)(
    const zext_object_pool_counts_t *counts, size_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_object_pool_reserve_t)(
    const zext_object_pool_counts_t *counts);
typedef z_result_t (ZEXT_CALL *zext_pfn_object_pool_place_t)(
    void *base, size_t len, const zext_object_pool_counts_t *counts);
typedef z_result_t (ZEXT_CALL *zext_pfn_object_pool_get_class_t)(
    size_t class_index, zext_object_pool_class_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_object_pool_release_t)(void);
typedef void (ZEXT_CALL *zext_pfn_channel_options_default_t)(
    zext_channel_options_t *options);
typedef bool (ZEXT_CALL *zext_pfn_channel_storage_held_t)(const void *storage);
typedef z_result_t (ZEXT_CALL *zext_pfn_channel_sample_storage_size_t)(
    const zext_channel_options_t *options, size_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_channel_sample_new_in_t)(
    z_owned_closure_sample_t *callback, zext_owned_channel_sample_t *channel,
    void *storage, size_t len, const zext_channel_options_t *options);
typedef z_result_t (ZEXT_CALL *zext_pfn_channel_sample_try_recv_t)(
    const zext_loaned_channel_sample_t *channel, z_owned_sample_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_channel_sample_recv_t)(
    const zext_loaned_channel_sample_t *channel, z_owned_sample_t *out,
    const z_clock_t *deadline);
typedef z_result_t (ZEXT_CALL *zext_pfn_channel_sample_get_counts_t)(
    const zext_loaned_channel_sample_t *channel, zext_channel_counts_t *out);
typedef const zext_loaned_channel_sample_t *(
    ZEXT_CALL *zext_pfn_channel_sample_loan_t)(
    const zext_owned_channel_sample_t *channel);
typedef zext_moved_channel_sample_t *(
    ZEXT_CALL *zext_pfn_channel_sample_move_t)(
    zext_owned_channel_sample_t *channel);
typedef void (ZEXT_CALL *zext_pfn_channel_sample_drop_t)(
    zext_moved_channel_sample_t *channel);
typedef void (ZEXT_CALL *zext_pfn_internal_channel_sample_null_t)(
    zext_owned_channel_sample_t *channel);
typedef bool (ZEXT_CALL *zext_pfn_internal_channel_sample_check_t)(
    const zext_owned_channel_sample_t *channel);
typedef z_result_t (ZEXT_CALL *zext_pfn_channel_query_storage_size_t)(
    const zext_channel_options_t *options, size_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_channel_query_new_in_t)(
    z_owned_closure_query_t *callback, zext_owned_channel_query_t *channel,
    void *storage, size_t len, const zext_channel_options_t *options);
typedef z_result_t (ZEXT_CALL *zext_pfn_channel_query_try_recv_t)(
    const zext_loaned_channel_query_t *channel, z_owned_query_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_channel_query_recv_t)(
    const zext_loaned_channel_query_t *channel, z_owned_query_t *out,
    const z_clock_t *deadline);
typedef z_result_t (ZEXT_CALL *zext_pfn_channel_query_get_counts_t)(
    const zext_loaned_channel_query_t *channel, zext_channel_counts_t *out);
typedef const zext_loaned_channel_query_t *(
    ZEXT_CALL *zext_pfn_channel_query_loan_t)(
    const zext_owned_channel_query_t *channel);
typedef zext_moved_channel_query_t *(ZEXT_CALL *zext_pfn_channel_query_move_t)(
    zext_owned_channel_query_t *channel);
typedef void (ZEXT_CALL *zext_pfn_channel_query_drop_t)(
    zext_moved_channel_query_t *channel);
typedef void (ZEXT_CALL *zext_pfn_internal_channel_query_null_t)(
    zext_owned_channel_query_t *channel);
typedef bool (ZEXT_CALL *zext_pfn_internal_channel_query_check_t)(
    const zext_owned_channel_query_t *channel);
typedef z_result_t (ZEXT_CALL *zext_pfn_channel_reply_storage_size_t)(
    const zext_channel_options_t *options, size_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_channel_reply_new_in_t)(
    z_owned_closure_reply_t *callback, zext_owned_channel_reply_t *channel,
    void *storage, size_t len, const zext_channel_options_t *options);
typedef z_result_t (ZEXT_CALL *zext_pfn_channel_reply_try_recv_t)(
    const zext_loaned_channel_reply_t *channel, z_owned_reply_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_channel_reply_recv_t)(
    const zext_loaned_channel_reply_t *channel, z_owned_reply_t *out,
    const z_clock_t *deadline);
typedef z_result_t (ZEXT_CALL *zext_pfn_channel_reply_get_counts_t)(
    const zext_loaned_channel_reply_t *channel, zext_channel_counts_t *out);
typedef const zext_loaned_channel_reply_t *(
    ZEXT_CALL *zext_pfn_channel_reply_loan_t)(
    const zext_owned_channel_reply_t *channel);
typedef zext_moved_channel_reply_t *(ZEXT_CALL *zext_pfn_channel_reply_move_t)(
    zext_owned_channel_reply_t *channel);
typedef void (ZEXT_CALL *zext_pfn_channel_reply_drop_t)(
    zext_moved_channel_reply_t *channel);
typedef void (ZEXT_CALL *zext_pfn_internal_channel_reply_null_t)(
    zext_owned_channel_reply_t *channel);
typedef bool (ZEXT_CALL *zext_pfn_internal_channel_reply_check_t)(
    const zext_owned_channel_reply_t *channel);
typedef z_result_t (ZEXT_CALL *zext_pfn_object_pool_get_kind_t)(
    size_t kind, zext_object_pool_kind_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_tls_memory_storage_size_t)(
    size_t links, size_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_tls_memory_place_t)(
    void *base, size_t len);
typedef z_result_t (ZEXT_CALL *zext_pfn_tls_memory_release_t)(void);
typedef z_result_t (ZEXT_CALL *zext_pfn_memory_provide_t)(
    zext_memory_area_t area, const zext_memory_t *memory);
typedef z_result_t (ZEXT_CALL *zext_pfn_session_get_memory_t)(
    const z_loaned_session_t *session, zext_session_memory_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_session_get_memory_row_t)(
    const z_loaned_session_t *session, size_t index,
    zext_session_memory_row_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_history_storage_size_t)(
    size_t samples, size_t sample_bytes, size_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_advanced_subscriber_storage_size_t)(
    size_t samples, size_t sample_bytes, size_t *out);
typedef void (ZEXT_CALL *zext_pfn_advanced_publisher_options_default_t)(
    zext_advanced_publisher_options_t *options);
typedef void (ZEXT_CALL *zext_pfn_advanced_subscriber_options_default_t)(
    zext_advanced_subscriber_options_t *options);
typedef z_result_t (ZEXT_CALL *zext_pfn_advanced_subscriber_get_losses_t)(
    const ze_loaned_advanced_subscriber_t *sub,
    zext_advanced_subscriber_losses_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_session_set_history_clock_t)(
    const z_loaned_session_t *session, zext_clock_read_fn *read,
    z_closure_drop_callback_t drop, void *context);
typedef z_result_t (ZEXT_CALL *zext_pfn_config_set_session_region_t)(
    z_loaned_config_t *config, void *base, size_t len);
typedef z_result_t (ZEXT_CALL *zext_pfn_config_get_session_region_size_t)(
    const z_loaned_config_t *config, size_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_session_region_get_state_t)(
    const void *base, zext_session_region_state_t *out);

typedef z_result_t (ZEXT_CALL *zext_pfn_config_get_plan_t)(
    const z_loaned_config_t *config, zext_config_plan_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_scout_storage_size_t)(
    const z_loaned_config_t *config, size_t *out);

/* The functions that name zenoh-pico's scouting types. */
#if defined(Z_FEATURE_SCOUTING) && Z_FEATURE_SCOUTING == 1
typedef z_result_t (ZEXT_CALL *zext_pfn_scout_in_t)(
    z_moved_config_t *config, z_moved_closure_hello_t *callback,
    const z_scout_options_t *options, void *storage, size_t len);
#endif

/* The functions that name zenoh-pico's advanced publication types. */
#if defined(Z_FEATURE_ADVANCED_PUBLICATION) && \
    Z_FEATURE_ADVANCED_PUBLICATION == 1
typedef z_result_t (ZEXT_CALL *zext_pfn_declare_advanced_publisher_t)(
    const z_loaned_session_t *session,
    ze_owned_advanced_publisher_t *publisher,
    const z_loaned_keyexpr_t *keyexpr,
    const ze_advanced_publisher_options_t *options,
    const zext_advanced_publisher_options_t *ext);
#endif

/* The functions that name zenoh-pico's advanced subscription types. */
#if defined(Z_FEATURE_ADVANCED_SUBSCRIPTION) && \
    Z_FEATURE_ADVANCED_SUBSCRIPTION == 1
typedef z_result_t (ZEXT_CALL *zext_pfn_declare_advanced_subscriber_t)(
    const z_loaned_session_t *session,
    ze_owned_advanced_subscriber_t *subscriber,
    const z_loaned_keyexpr_t *keyexpr, z_moved_closure_sample_t *callback,
    ze_advanced_subscriber_options_t *options,
    const zext_advanced_subscriber_options_t *ext);
#endif

#ifdef __cplusplus
}
#endif

#endif /* INCLUDE_ZEXT_MEMORY_H */
