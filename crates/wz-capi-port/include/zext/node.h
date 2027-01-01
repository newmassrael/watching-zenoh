/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * zext/node.h -- the node's services: a clock the program registers, the event
 * log, the library's own log handed to the program, the supervisor, the
 * resource snapshot and a time base the program supplies.
 *
 * Part of zext.h, whose opening comment states the rules every declaration
 * here follows; a program includes zext.h after zenoh-pico.h.
 */

#ifndef INCLUDE_ZEXT_NODE_H
#define INCLUDE_ZEXT_NODE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include "api.h"
#include "errors.h"
#include "handles.h"

#ifdef __cplusplus
extern "C" {
#endif

/* ================================================ constants */

/* What the program tells the library about the clock it registered
 * (zext_clock_report). Since revision @abi-revision(zext-final-form). */
typedef uint8_t zext_clock_event_t;
#define ZEXT_CLOCK_SYNC_ACQUIRED ((zext_clock_event_t)0)    /* it follows a
                                                               reference */
#define ZEXT_CLOCK_SYNC_LOST ((zext_clock_event_t)1)        /* the reference is
                                                               gone */
#define ZEXT_CLOCK_HOLDOVER_EXPIRED ((zext_clock_event_t)2) /* the program's
                                                               bound on running
                                                               without a
                                                               reference has
                                                               passed */

/* What a read of the event log found (zext_event_t's kind). Since revision
 * @abi-revision(zext-final-form). */
typedef uint8_t zext_event_kind_t;
#define ZEXT_EVENT_RECORD ((zext_event_kind_t)0) /* an event */
#define ZEXT_EVENT_EMPTY ((zext_event_kind_t)1)  /* nothing newer than the
                                                    cursor */
#define ZEXT_EVENT_LOST ((zext_event_kind_t)2)   /* events were overwritten
                                                    before they were read;
                                                    sequence is how many */

/* What the library itself writes into the event log. A program numbers its
 * own sources and levels; the library's events carry level 255 and a source
 * from 0xFF00 up, so a program keeps its sources below
 * ZEXT_EVENT_SOURCE_LIBRARY and a reader that filters by level keeps 255 to
 * see what the node says about itself. A source is assigned once and never
 * reused; the integers of each are written beside it. */
typedef uint16_t zext_event_source_t;
#define ZEXT_EVENT_LEVEL_LIBRARY ((uint8_t)255)
#define ZEXT_EVENT_SOURCE_LIBRARY ((zext_event_source_t)0xFF00)
/* A supervised checkpoint missed its deadline (a build with the supervision
 * capability too). One integer: the checkpoint's number. */
#define ZEXT_EVENT_SOURCE_SUPERVISION_EXPIRED ((zext_event_source_t)0xFF00)
/* A listener of a tls/ link took a connection and ended it without a stream
 * (a build with the secure channel). Two integers: why, and the
 * channel's own code. This is how a program sees that the arena or the key
 * store had no room for a handshake, which a peer sees only as a closed
 * connection. */
#define ZEXT_EVENT_SOURCE_TLS_HANDSHAKE_DROPPED ((zext_event_source_t)0xFF01)
#define ZEXT_EVENT_TLS_DROP_STALLED ((uint64_t)0) /* a peer that stalled past
                                                     the accept budget; the
                                                     code is 0 */
#define ZEXT_EVENT_TLS_DROP_NO_ROOM ((uint64_t)1) /* the arena or the key store
                                                     had no room; the code is
                                                     the channel's */
#define ZEXT_EVENT_TLS_DROP_OTHER ((uint64_t)2)   /* any other failure, or a
                                                     peer the policy refused;
                                                     the code is the
                                                     channel's, 0 where it has
                                                     none */
/* An instance key reported the samples it dropped (a build with the
 * instance-key capability too; see zext_instance_keyer_new_in). Three integers:
 * why the latest of them was dropped, which key field, and how many were
 * dropped since the last report. */
#define ZEXT_EVENT_SOURCE_INSTANCE_KEY_DROPPED ((zext_event_source_t)0xFF02)
#define ZEXT_EVENT_INSTANCE_KEY_UNDECODABLE ((uint64_t)0) /* the payload is not
                                                             a message of the
                                                             schema */
#define ZEXT_EVENT_INSTANCE_KEY_ABSENT ((uint64_t)1)      /* a key field with
                                                             presence is
                                                             absent */
#define ZEXT_EVENT_INSTANCE_KEY_NOT_LISTED ((uint64_t)2)  /* a key value is in
                                                             no list */

/* How serious a record of the library's log is (zext_log_record_t's level),
 * and the least serious one zext_log_set_level hands on. Since revision
 * @abi-revision(zextlog-1207). */
typedef uint8_t zext_log_level_t;
#define ZEXT_LOG_LEVEL_OFF ((zext_log_level_t)0) /* no record */
#define ZEXT_LOG_LEVEL_ERROR ((zext_log_level_t)1)
#define ZEXT_LOG_LEVEL_WARN ((zext_log_level_t)2) /* a link's end and an endpoint
                                                     that came to no link */
#define ZEXT_LOG_LEVEL_INFO ((zext_log_level_t)3)
#define ZEXT_LOG_LEVEL_DEBUG ((zext_log_level_t)4)
#define ZEXT_LOG_LEVEL_TRACE ((zext_log_level_t)5)

/* The state of a supervised checkpoint (zext_supervision_get_state). Since
 * revision @abi-revision(zext-final-form). */
typedef uint8_t zext_supervision_state_t;
#define ZEXT_SUPERVISION_DISARMED ((zext_supervision_state_t)0) /* not
                                                                   supervised */
#define ZEXT_SUPERVISION_ARMED ((zext_supervision_state_t)1)    /* supervised,
                                                                   and fed in
                                                                   time */
#define ZEXT_SUPERVISION_EXPIRING ((zext_supervision_state_t)2) /* its
                                                                   callback is
                                                                   running */
#define ZEXT_SUPERVISION_EXPIRED ((zext_supervision_state_t)3)  /* its
                                                                   callback has
                                                                   run */

/* Which readings a resource source answers (zext_resource_reading_t's
 * available), one bit each. */
typedef uint16_t zext_snapshot_parts_t;
#define ZEXT_SNAPSHOT_HAS_CPU ((zext_snapshot_parts_t)1)
#define ZEXT_SNAPSHOT_HAS_HEAP ((zext_snapshot_parts_t)2)
#define ZEXT_SNAPSHOT_HAS_TASKS ((zext_snapshot_parts_t)4)

/* ================================================ types */

/* One event of the log, as zext_event_read writes it into a struct whose
 * struct_size the program set (zext.h, SIZED STRUCTS). 32 bytes on every
 * target: struct_size takes 8 on each. Since revision
 * @abi-revision(zext-final-form). */
typedef struct zext_event_t {
  size_t struct_size; /* sizeof this struct, set by the program */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  uint64_t sequence;  /* the event's number in the log; for _LOST, how many are
                         gone */
  uint64_t timestamp; /* an NTP64 word, 0 where the clock did not know the
                         date */
  zext_event_source_t source; /* what said it: the program's own number, or a
                                 ZEXT_EVENT_SOURCE_* */
  zext_event_kind_t kind; /* ZEXT_EVENT_RECORD, _EMPTY or _LOST */
  uint8_t level;          /* how serious, in the program's own scale */
  uint8_t arg_count;      /* how many integers the event carries */
  uint8_t reserved[3];    /* zero */
} zext_event_t;

/* One record of the library's log, lent to the sink's write for the call
 * only: its texts are the library's and valid until write returns. 32 bytes
 * on a 64-bit target, 20 on a 32-bit one. struct_size is the bytes the
 * library filled: a later revision appends members at the end, so a sink
 * reads a member only when it ends at or under struct_size. Since revision
 * @abi-revision(zextlog-1207). */
typedef struct zext_log_record_t {
  size_t struct_size;     /* the bytes the library filled */
  const char *module;     /* the part of the library that wrote it,
                             NUL-terminated, one of: "session" (the
                             session's own work), "link" (a link's end and
                             an endpoint that came to no link), "log" (the
                             dropped records), "machine" (the steps of
                             the state machines that run the session's
                             protocol) */
  const char *message;    /* NUL-terminated */
  uint32_t dropped;       /* how many records a full ring dropped before this
                             one, stopping at the highest: set on the record a
                             delivery hands on first when it dropped any, 0 on every other */
  zext_log_level_t level; /* ZEXT_LOG_LEVEL_ERROR to _TRACE */
  bool truncated;         /* the message was cut at the build's
                             LOG_MESSAGE_BYTES, at its last whole
                             character */
  uint8_t reserved[2];    /* zero */
} zext_log_record_t;

/* The program's sink (zext_log_set_callback). write is required; drop may be
 * NULL. struct_size is sizeof(zext_log_sink_t) as the program's header
 * declares it (THE SIZE OF A TABLE, at zext_transport_new_in). A vtable: its
 * context comes first, as the receiver. Since revision
 * @abi-revision(zextlog-1207). */
typedef struct zext_log_sink_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  void *context;
  void (ZEXT_CALL *write)(void *context, const zext_log_record_t *record);
  void (ZEXT_CALL *drop)(void *context);
} zext_log_sink_t;

/* A supervised checkpoint that missed its deadline, lent to the callback
 * (zext_owned_closure_supervision_t) for the call only. 16 bytes on a 64-bit
 * target, 8 on a 32-bit one. struct_size is the bytes the library filled:
 * a later revision appends members at the end, so a callback reads a member
 * only when it ends at or under struct_size. Since revision
 * @abi-revision(zext-final-form). */
typedef struct zext_supervision_expiry_t {
  size_t struct_size;  /* the bytes the library filled */
  uint8_t checkpoint;  /* the checkpoint's number */
  uint8_t reserved[sizeof(size_t) - 1]; /* zero */
} zext_supervision_expiry_t;

/* What a resource source writes: the readings it has, and which of them it
 * has. A field whose bit in available is clear is not read, whatever the
 * source left in it. The library hands the source the struct with struct_size
 * set to its bytes, every field zeroed, and the source writes no byte past
 * struct_size: a field is only ever added at the end, so a source compiled
 * before it leaves it unanswered. A reserved byte the source left other than
 * zero, or a bit of available this library does not know, makes the whole
 * answer no answer: what it means, this library cannot tell, which its log is
 * told once for each source. 32 bytes on
 * every target: struct_size takes 8 on each. Since revision
 * @abi-revision(sources-are-closures). */
typedef struct zext_resource_reading_t {
  size_t struct_size; /* set by the library; see above */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  uint64_t heap_in_use;     /* bytes on the heap in use now */
  uint64_t heap_high_water; /* the most bytes there have been in use */
  zext_snapshot_parts_t available; /* the ZEXT_SNAPSHOT_HAS_* bits */
  uint16_t cpu_permille; /* busy share since the last reading, in thousandths */
  uint16_t tasks;        /* how many tasks the node runs */
  uint16_t reserved;     /* zero */
} zext_resource_reading_t;

/* The program's resource source (zext_snapshot_set_source): fills out and
 * answers Z_OK, or answers any other code when it cannot answer at all, which
 * takes the snapshot with no part available. It runs on the thread that
 * called zext_snapshot_poll, with no lock of the library held, so it may call
 * any of these functions. Since revision @abi-revision(zext-final-form). */
typedef z_result_t ZEXT_CALL zext_snapshot_source_fn(zext_resource_reading_t *out,
                                                     void *context);

/* The time base's types (zext_time_base_t and its owned, loaned and moved
 * forms) and the supervision closure (zext_owned_closure_supervision_t and its
 * forms) are declared in zext/handles.h. */

/* ================================================ the clock source
 *
 * A clock the program registers, which z_timestamp_new then stamps with in
 * place of the system clock: a disciplined hardware clock, or a time master
 * on the device's bus. Requires: the clock-source capability.
 *
 * zext_clock_source_register registers a clock after those already
 * registered: the first that can say what time it is answers. If every
 * registered clock is unable to, the library knows no date, and
 * z_timestamp_new fails; it does not fall back to the system clock of a clock
 * the program chose. out_handle receives the handle
 * zext_clock_source_unregister takes and may be NULL. Z_OK; ZEXT_ERR_NULL for
 * a NULL read; ZEXT_ERR_OVERFLOW when the registry's places are all taken.
 *
 * The library takes read, drop and context as one closure, whatever it
 * answers. drop, which may be NULL, runs once with context, after the last
 * read has returned: read is not called after it, and context is the
 * program's again. It runs when the clock is unregistered, when
 * zext_object_pool_release lets go of the registry, and before
 * zext_clock_source_register returns when it refuses the clock; where a read
 * of the clock is running then, it runs as the last of them returns, on that
 * thread. It runs with no lock of the library held. context must stay valid
 * until then, and with no drop until the program knows that no read runs. So
 * a program lets go of what context points to in drop, and not because
 * zext_clock_source_unregister or zext_object_pool_release returned: a read
 * may still run then. Since revision @abi-revision(sources-are-closures);
 * before it, both waited for the reads.
 *
 * The registry is the process's instruments', its places laid in the block
 * the process's first object reserves (z_config_default, or any other first
 * object), after the event log's, as many as the runtime limits stated before
 * it say (CLOCK_SOURCES, at most the build's). zext_object_pool_release gives
 * the block back and the registry with it, its clocks too. Each of the three
 * functions before the first object answers ZEXT_ERR_PROCESS_NOT_OPEN, and
 * after the release, until a next first object opens a new registry,
 * ZEXT_ERR_PROCESS_RELEASED: nothing is registered, removed or reported. With
 * no clock registered, z_timestamp_new reads the system clock. Neither the
 * release nor an unregistration waits for a read that runs. Since revision
 * @abi-revision(process-instruments-hold-the-clock-registry).
 *
 * zext_clock_source_unregister removes a clock registered earlier: no read of
 * it begins after this returns, and its drop runs as said above. A clock may
 * unregister itself from inside its read. Z_OK; Z_EINVAL for a handle that is
 * not registered, which a handle of a registry released is not.
 *
 * zext_clock_report tells the library about the registered clock. The library
 * cannot know whether the clock follows a reference; the program can. A build
 * whose clock-quality-stamping policy is trusted-only stamps no data until
 * the program has reported ZEXT_CLOCK_SYNC_ACQUIRED: an advanced publisher,
 * every sample of which carries a time, refuses its put and delete until
 * then, and nothing is sent. z_timestamp_new, a program reading the clock, is
 * given its time whatever its standing. Z_OK; Z_EINVAL for another value.
 * Reporting what is already so is not an error.
 *
 * zext_clock_get_time reads the time since the Unix epoch, as whole seconds
 * and the nanoseconds within the second, from the clock z_timestamp_new
 * reads, with no session: the first registered clock that can say what time
 * it is, the system clock when none is registered. Z_OK with both written;
 * ZEXT_ERR_NULL for a NULL secs or nanos; ZEXT_ERR_TIMESTAMP_GENERATION_FAILED
 * when clocks are registered and none can say, both left as they were (the
 * system clock does not stand in). No session's last time given and no
 * stamping policy is applied: two reads may answer the same time. Since
 * revision @abi-revision(clock-get-time). */
#if defined(ZEXT_FEATURE_CLOCK_SOURCE) && ZEXT_FEATURE_CLOCK_SOURCE == 1
ZEXT_API z_result_t ZEXT_CALL
zext_clock_source_register(uint32_t *out_handle, zext_clock_read_fn *read,
                           z_closure_drop_callback_t drop, void *context);
ZEXT_API z_result_t ZEXT_CALL zext_clock_source_unregister(uint32_t handle);
ZEXT_API z_result_t ZEXT_CALL zext_clock_report(zext_clock_event_t event);
ZEXT_API z_result_t ZEXT_CALL zext_clock_get_time(uint64_t *secs,
                                                  uint32_t *nanos);
#endif /* ZEXT_FEATURE_CLOCK_SOURCE */

/* ================================================ the event log
 *
 * A ring of fixed-size records that the library and the program write events
 * into and that a program reads back. An event is a level, a source and up to
 * EVENT_RECORD_ARGS integers (a build limit); it carries no text, the format
 * it is read with is a constant the reader holds, keyed by the source.
 * Requires: the event-ring capability.
 *
 * The log is one ring for the process. When it is full, the build's
 * event-ring-full policy says which event is given up: the oldest
 * (overwrite-oldest) or the new one (drop-newest).
 *
 * The ring is the process's instruments', laid in the block the process's
 * first object reserves (z_config_default, or any other first object), its
 * slots as many as the runtime limits stated before it say
 * (EVENT_RING_SLOTS, at most the build's). zext_object_pool_release gives
 * the block back and the ring with it. A function before the first object
 * answers ZEXT_ERR_PROCESS_NOT_OPEN, and one after the release, until a
 * next first object opens a new ring, ZEXT_ERR_PROCESS_RELEASED: nothing
 * is written or read, and a cursor does not move. Since revision
 * @abi-revision(process-instruments-opened-by-first-object). */
#if defined(ZEXT_FEATURE_EVENT_RING) && ZEXT_FEATURE_EVENT_RING == 1
/* Write an event. args is arg_count integers (NULL when 0); the log keeps as
 * many as the build allows. The time is the clock's now: the clocks the
 * program registered, or the system clock.
 *
 * Z_OK; ZEXT_ERR_OVERFLOW when a full log under drop-newest refused the event
 * (it is counted); ZEXT_ERR_NULL for a NULL args with a count;
 * ZEXT_ERR_PROCESS_NOT_OPEN or ZEXT_ERR_PROCESS_RELEASED with no ring. */
ZEXT_API z_result_t ZEXT_CALL zext_event_emit(uint8_t level,
                                                zext_event_source_t source,
                                              const uint64_t *args,
                                              size_t arg_count);

/* Read the event at *cursor, the number the program reads next (0 at the
 * start); it moves past the event read, or past the events that were lost.
 * out receives the result, and the event's integers go to args, up to
 * args_capacity of them (args may be NULL when that is 0): out's arg_count is
 * how many the event has, so one past args_capacity says how many were left
 * out. Any number of
 * programs read the same log, each with a cursor of its own. Z_OK;
 * ZEXT_ERR_NULL for a NULL cursor or out; Z_EINVAL for a struct_size short of
 * the base, nothing read or written; ZEXT_ERR_PROCESS_NOT_OPEN or
 * ZEXT_ERR_PROCESS_RELEASED with no ring. */
ZEXT_API z_result_t ZEXT_CALL zext_event_read(uint64_t *cursor,
                                              zext_event_t *out, uint64_t *args,
                                              size_t args_capacity);

/* Move the log's read mark: every event before sequence number upto has been
 * read and may be overwritten. Only forward. Under overwrite-oldest nothing
 * waits for it; under drop-newest it is what makes room. Z_OK;
 * ZEXT_ERR_PROCESS_NOT_OPEN or ZEXT_ERR_PROCESS_RELEASED with no ring. Since
 * revision @abi-revision(zext-final-form). */
ZEXT_API z_result_t ZEXT_CALL zext_event_advance(uint64_t upto);

/* Write to out how many events a full log refused under drop-newest, which
 * stops at 4294967295; 0 under overwrite-oldest. Z_OK;
 * ZEXT_ERR_PROCESS_NOT_OPEN or ZEXT_ERR_PROCESS_RELEASED with no ring;
 * ZEXT_ERR_NULL for a NULL out. Zeroed on every error. Since revision
 * @abi-revision(one-value-by-its-code). */
ZEXT_API z_result_t ZEXT_CALL zext_event_get_dropped(uint64_t *out);
#endif /* ZEXT_FEATURE_EVENT_RING */

/* ================================================ the library's log
 *
 * The records the library writes about itself, handed to a sink the program
 * sets: a link that ended and why (its kind in words and the stack's number),
 * an endpoint that came to no link, a write addressed to a node no link reaches
 * and, at ZEXT_LOG_LEVEL_INFO, a get that asked nobody. The last two answer
 * Z_OK, and each is told at the first of its session and at each doubling of
 * their count, naming no node and no key. Requires: the log-sink capability. A
 * build without it formats no record.
 *
 * A message whose id names no kind (0x08 to 0x18) ends the link whose frame it
 * comes in: an ERROR record names the id and the link, and the WARN record of
 * the link's end follows it. One of a group's member, or sent in fragments, is
 * dropped with the ERROR record alone. A message of a kind the protocol assigns
 * and this build does not read is passed over with the rest of its frame: a
 * WARN record tells the first of each kind, and the link goes on. A query sent
 * to a build that has gets and no queryable is the exception: it ends the link.
 *
 * A record at the level or a more serious one is formatted where it is
 * written into a ring of the library's context, the head of the block its
 * object pools lie in (LOG_RECORDS_HELD records of LOG_MESSAGE_BYTES, build
 * limits), with no heap; a record below the level
 * costs one comparison and is not formatted, and with no sink set none is.
 * The level starts at ZEXT_LOG_LEVEL_WARN. A full ring drops the newest
 * record and counts it: the next delivery hands on first one record of module
 * "log" that says how many, its dropped set to the count. A message
 * longer than LOG_MESSAGE_BYTES is cut and marked truncated.
 *
 * THE THREAD WRITE IS CALLED ON. The records are handed on later, by a thread
 * that holds no lock of the library, one thread at a time:
 *   - in a session the library drives, on the thread of its read task, at the
 *     end of each pass: write runs on a thread of the library, and while it
 *     runs that session reads nothing, so a write that blocks stops the
 *     session's reading;
 *   - in a session the application drives (zext_config_set_drive), at the end
 *     of each step (zext_session_step), on its drive thread, and never inside
 *     a call into the program's transport;
 * @arm(single-threaded)
 *     zp_read and zp_spin_once are such steps too;
 * @arm-end
 *   - at the return of a call that opens or closes a session or scouts, plans a
 *     config, or reads a document or an open table, whatever it answers, on the
 *     calling thread.
 * A delivery hands on the records the ring held when it began; a record
 * written from inside write is handed on by the next. write may call any
 * function but the two below, which answer ZEXT_ERR_LOG_REENTERED there; a
 * step of the session it is delivering for answers ZEXT_ERR_STEP_REENTERED. */
#if defined(ZEXT_FEATURE_LOG_SINK) && ZEXT_FEATURE_LOG_SINK == 1
/* Set the sink, or none with NULL; its members are copied. The sink it
 * replaces is handed nothing more, and its drop runs once before this
 * returns; records the ring holds go to the new sink. A call made while
 * another thread is in the sink's write waits for that write to return, so
 * a write must not wait for a thread that sets the sink. A sink reserves the
 * library's context when no object has, so a program that hands its block
 * over (zext_object_pool_place) does so before it sets a sink, and
 * zext_object_pool_release keeps the context while a sink is set. Z_OK;
 * ZEXT_ERR_NULL for a NULL write; Z_EINVAL for a struct_size short of the
 * base; ZEXT_ERR_UNSUPPORTED for a struct_size past this library's table
 * whose bytes past it are not all zero, or when another logger of the process
 * took the library's log first; ZEXT_ERR_SYSTEM_OUT_OF_MEMORY when no context
 * is reserved and the build's memory has none to give for one;
 * ZEXT_ERR_LOG_REENTERED from inside the sink's write or drop. Nothing changed
 * on an error but the context's reservation. Since revision
 * @abi-revision(zextlog-1207). */
ZEXT_API z_result_t ZEXT_CALL
zext_log_set_callback(const zext_log_sink_t *sink);

/* Hand on records at level and more serious ones; ZEXT_LOG_LEVEL_OFF hands
 * on none. Z_OK; Z_EINVAL for a level past ZEXT_LOG_LEVEL_TRACE;
 * ZEXT_ERR_LOG_REENTERED from inside the sink's write or drop. Nothing changed
 * on an error. Since revision @abi-revision(zextlog-1207). */
ZEXT_API z_result_t ZEXT_CALL zext_log_set_level(zext_log_level_t level);
#endif /* ZEXT_FEATURE_LOG_SINK */

/* ================================================ the supervisor
 *
 * Checkpoints a program feeds, each with a deadline, and a callback called
 * once for a checkpoint that missed its deadline. Requires: the supervision
 * capability. How many checkpoints there are is a limit of the process's
 * runtime (SUPERVISION_CHECKPOINTS, zext_runtime_limits_apply_document), at
 * most the build's, numbered from 0.
 *
 * A program that must keep making progress starts a checkpoint with a timeout
 * and feeds it on every pass, and calls zext_supervision_check on its own
 * cadence: the library holds no thread and no timer. The supervisor is
 * healthy only while every checkpoint that is supervised has been fed in
 * time, so a node that feeds a hardware watchdog feeds it when
 * zext_supervision_get_healthy wrote true, and from nowhere else. Time is
 * milliseconds on the monotonic clock.
 *
 * THE CALLBACK is a closure the library owns once it is set. It runs on the
 * thread that called zext_supervision_check, as one of the program's
 * callbacks, with no lock of the library held, so it may call any of these
 * functions. */
#if defined(ZEXT_FEATURE_SUPERVISION) && ZEXT_FEATURE_SUPERVISION == 1
/* Set the callback from a moved closure, or clear it with NULL. The library
 * takes the closure on every path; one with no call clears the callback too,
 * and is dropped before this returns. With none set, an expired checkpoint is
 * still marked expired and makes the supervisor unhealthy.
 *
 * The callback it replaces is dropped once, after its last call has returned:
 * before this returns, or by that call where a zext_supervision_check is in
 * it. This waits for no call, so a callback may replace or clear itself. Z_OK.
 * Since revision @abi-revision(supervision-callback-closure). */
ZEXT_API z_result_t ZEXT_CALL
zext_supervision_set_callback(zext_moved_closure_supervision_t *callback);

/* Begin supervising a checkpoint, with a deadline timeout_ms after now and
 * after each feed. A checkpoint already supervised is left as it is. Z_OK;
 * Z_EINVAL for a checkpoint the process does not watch, or a timeout of
 * 0 or past 2147483647. */
ZEXT_API z_result_t ZEXT_CALL zext_supervision_start(uint8_t checkpoint,
                                                     uint32_t timeout_ms);

/* The program made progress: start the checkpoint's deadline again. A
 * checkpoint that is not armed ignores it, so a feed after an expiry does not
 * hide it (the build's supervision-after-expiry policy can have such a feed
 * supervise the checkpoint again). Z_OK; Z_EINVAL for a checkpoint the
 * process does not watch. */
ZEXT_API z_result_t ZEXT_CALL zext_supervision_feed(uint8_t checkpoint);

/* Stop supervising a checkpoint. Z_OK; ZEXT_ERR_GENERIC when its callback is
 * running: it does not stop until that returns; Z_EINVAL for a checkpoint
 * the process does not watch. */
ZEXT_API z_result_t ZEXT_CALL zext_supervision_stop(uint8_t checkpoint);

/* Look at every supervised checkpoint now and call the callback once for each
 * whose deadline has passed. Z_OK. */
ZEXT_API z_result_t ZEXT_CALL zext_supervision_check(void);

/* Write to out whether every supervised checkpoint is armed. Z_OK;
 * ZEXT_ERR_NOT_FOUND with none supervised, which is no health to tell;
 * ZEXT_ERR_NULL for a NULL out. False on every error. Since revision
 * @abi-revision(one-value-by-its-code). */
ZEXT_API z_result_t ZEXT_CALL zext_supervision_get_healthy(bool *out);

/* Write to out the state of a checkpoint, a ZEXT_SUPERVISION_*. Z_OK;
 * Z_EINVAL for a checkpoint the process does not watch; ZEXT_ERR_NULL for a
 * NULL out. Zeroed on every error. Since revision
 * @abi-revision(one-value-by-its-code). */
ZEXT_API z_result_t ZEXT_CALL
zext_supervision_get_state(uint8_t checkpoint, zext_supervision_state_t *out);
#endif /* ZEXT_FEATURE_SUPERVISION */

/* ================================================ the resource snapshot
 *
 * A fixed-layout, versioned record of the CPU use, the heap and the tasks the
 * platform reports, and of how the messages the session received were spaced.
 * Requires: the resource-snapshot capability.
 *
 * The platform is the program's: it sets a source that answers what it can,
 * and a part it cannot answer is marked unavailable in the record, not read as
 * zero. The library holds no thread and no timer: the program calls
 * zext_snapshot_poll on its own cadence, which takes a snapshot when the
 * build's period (SNAPSHOT_PERIOD_MS) has passed since the last, and
 * zext_snapshot_read copies the latest out as bytes.
 *
 * The record states its own size (bytes 2 and 3) and its histogram's bucket
 * count (byte 4), and a reader reads the count from there, never from what it
 * was told of the build: a record carries at most the build's
 * SNAPSHOT_HISTOGRAM_BUCKETS, and fewer where the runtime limits of the node
 * that took it stated fewer. The buckets keep one scale whatever their count,
 * the last holding every interval above it. A reader that takes its own count
 * for the record's is outside this contract. Since revision
 * @abi-revision(snapshot-states-its-bucket-count). */
#if defined(ZEXT_FEATURE_RESOURCE_SNAPSHOT) && ZEXT_FEATURE_RESOURCE_SNAPSHOT == 1
/* Set the source, or clear it with a NULL read. With none set, a snapshot is
 * still taken, with the message counts and no part of the platform's. The
 * source must be safe to call from the thread that calls zext_snapshot_poll.
 *
 * The library takes read, drop and context as one closure. drop, which may be
 * NULL, runs once with context, after the last read has returned: when
 * another source takes its place or it is cleared, or, where a read of it is
 * running then, as the last of them returns, on that thread; for a NULL read,
 * before this returns. It runs with no lock of the library held. context must
 * stay valid until then, and with no drop until the program knows that no
 * read runs: a program lets go of what context points to in drop, and not
 * because this returned. A source may set another or clear itself from inside
 * its read. Z_OK. Since revision @abi-revision(sources-are-closures). */
ZEXT_API z_result_t ZEXT_CALL
zext_snapshot_set_source(zext_snapshot_source_fn *read,
                         z_closure_drop_callback_t drop, void *context);

/* Take a snapshot if the build's period has passed since the last, of the
 * session's received messages and whatever the source answers; out_taken
 * (which may be NULL) receives whether one was. Z_OK; ZEXT_ERR_NULL for a
 * null or spent session. False on every error. The first call takes one.
 * Since revision @abi-revision(one-value-by-its-code). */
ZEXT_API z_result_t ZEXT_CALL
zext_snapshot_poll(const z_loaned_session_t *session, bool *out_taken);

/* The most bytes zext_snapshot_read writes: the size of a record of the
 * build's SNAPSHOT_HISTOGRAM_BUCKETS, which a record of fewer buckets stays
 * under. Since revision @abi-revision(zext-final-form). */
ZEXT_API size_t ZEXT_CALL zext_snapshot_get_size(void);

/* Copy the latest snapshot into out, which has room for capacity bytes, and
 * write its length to length, the size its header states. The record is
 * little-endian and starts with its own layout version, size and bucket count,
 * so a reader of an older build can tell a newer one. Z_OK; ZEXT_ERR_GENERIC before the first snapshot; ZEXT_ERR_OVERFLOW
 * when capacity is less than zext_snapshot_get_size; ZEXT_ERR_NULL for a null
 * out or length. */
ZEXT_API z_result_t ZEXT_CALL zext_snapshot_read(uint8_t *out, size_t capacity,
                                                 size_t *length);
#endif /* ZEXT_FEATURE_RESOURCE_SNAPSHOT */

/* ================================================ a time base the program supplies
 *
 * The clock the timers of a session run on, in place of the system's
 * monotonic clock: a program that runs its sessions on a time of its own (a
 * network simulator's, paused, or faster or slower than the wall clock) hands
 * the library a read of that time, and a session opened from a config given
 * it times its lease, its keep-alive, its handshake and its other deadlines
 * by it. A deadline then passes when the program's time passes it, however
 * long the wall clock has run. Requires: the time-base capability.
 *
 * THE READ. now_ns(context) answers the program's time in nanoseconds since
 * an epoch of its choosing. It is called from whichever thread reads a
 * session's clock, possibly several at once, and must be safe to call that
 * way; it must not drop the time base. A reading below one already given is
 * read as the one already given: the time never goes back.
 *
 * TELLING THE LIBRARY THE TIME MOVED. A library that steps its sessions
 * reads the time at each step the program has it take, so a deadline the
 * program's time has passed is acted on at the next step.
 * @arm(multi-threaded)
 * A pass of the read task is such a step.
 * @arm-end
 * @arm(single-threaded)
 * zp_read and zp_spin_once are such steps.
 * @arm-end
 * Where the sessions wait on threads of their own, such a wait ends only
 * when the program says its time has moved on: zext_time_base_advanced. Call
 * it each time the time moves on, whichever build the program links.
 *
 * WHO OWNS WHAT. The program makes the time base (zext_time_base_new_in) in
 * storage of its own and holds it until zext_time_base_drop. STORAGE OF THE
 * PROGRAM'S (zext.h) says where it may lie, what holds it beside the program
 * and when the storage is free. Beside a config and a session, each of these
 * holds a time base given to it, until the call named has returned, a replay
 * subscriber at times for longer:
 *   a stream supervisor     zext_stream_supervisor_drop
 *   a replay subscriber     zext_replay_subscriber_drop
 *   a transfer receiver     zext_transfer_receiver_drop
 *   a bound transfer endpoint
 *                           zext_transfer_endpoint_drop
 * A callback of the library's for a replay subscriber may still run as
 * zext_replay_subscriber_drop returns, on another thread or around that call.
 * The subscriber then holds the time base until that callback has ended, and
 * lets go of it only after its closure's drop has run: that drop does not say
 * that the storage of the time base is free. The table's drop says it.
 * The table's drop(context), when it is not NULL, runs once, after the last
 * read, when the last of them let go.
 */
#if defined(ZEXT_FEATURE_TIME_BASE) && ZEXT_FEATURE_TIME_BASE == 1
/* The bytes of storage a time base takes, wherever the storage starts, written
 * to out. Z_OK; ZEXT_ERR_NULL for a NULL out. Since revision
 * @abi-revision(storage-told-its-length). */
ZEXT_API z_result_t ZEXT_CALL zext_time_base_storage_size(size_t *out);

/* A time base over the calls in time_base, which are copied, lying in the len
 * bytes at storage. this_ holds the null state on every error, and storage is
 * then not written. Z_OK; ZEXT_ERR_NULL for a NULL this_, storage or
 * time_base, or a NULL now_ns; Z_EINVAL for a struct_size short of the
 * base, or a len under what zext_time_base_storage_size answers;
 * ZEXT_ERR_UNSUPPORTED for a struct_size past this library's table whose
 * bytes past it are not all zero. Since revision
 * @abi-revision(storage-told-its-length). */
ZEXT_API z_result_t ZEXT_CALL zext_time_base_new_in(
    zext_owned_time_base_t *this_, void *storage, size_t len,
    const zext_time_base_t *time_base);

/* The session opened from config times its deadlines by time_base; a second
 * call replaces the first. The config holds a reference of its own. Z_OK;
 * ZEXT_ERR_NULL for a NULL config, a NULL time base or the null state. Since
 * revision @abi-revision(zext-final-form). */
ZEXT_API z_result_t ZEXT_CALL
zext_config_set_time_base(z_loaned_config_t *config,
                          const zext_loaned_time_base_t *time_base);

/* The program's time has moved on: every wait of a session on time_base whose
 * time has come by the program's reading now ends. Z_OK; ZEXT_ERR_NULL for a
 * NULL time base or the null state. */
ZEXT_API z_result_t ZEXT_CALL
zext_time_base_advanced(const zext_loaned_time_base_t *time_base);

ZEXT_API const zext_loaned_time_base_t *ZEXT_CALL
zext_time_base_loan(const zext_owned_time_base_t *this_);
ZEXT_API zext_moved_time_base_t *ZEXT_CALL
zext_time_base_move(zext_owned_time_base_t *this_);
ZEXT_API void ZEXT_CALL zext_time_base_drop(zext_moved_time_base_t *this_);
ZEXT_API void ZEXT_CALL
zext_internal_time_base_null(zext_owned_time_base_t *this_);
ZEXT_API bool ZEXT_CALL
zext_internal_time_base_check(const zext_owned_time_base_t *this_);
#endif /* ZEXT_FEATURE_TIME_BASE */

/* ================================================ an entropy source the program supplies
 *
 * The random bytes of a session, in place of the operating system's
 * generator: a program that runs its sessions in a simulation of its own
 * (seeded, replayed, or with the system's generator made to fail so a hidden
 * draw shows) hands the library a fill, and a session opened from a config
 * given it draws every random byte from it: its zid when the config states
 * none, the key its cookies are sealed with, the nonces of its handshakes and
 * the first sequence numbers of its links. A session opened from a config
 * given none draws from the operating system's generator. z_random_* are the
 * program's own calls and stay the system's. Requires: the entropy-source
 * capability, off by default and on in the host profiles. Since revision
 * @abi-revision(entropy-source).
 *
 * THE FILL. fill(context, buf, len) writes len random bytes at buf and
 * answers Z_OK; any other answer is a source that gave none, and the draw
 * that asked fails as it would on a failing system generator (an open that
 * draws its zid is refused). It is called from whichever thread draws for a
 * session, possibly several at once, and must be safe to call that way; it
 * must not drop the source.
 *
 * WHO OWNS WHAT. The program makes the source (zext_entropy_new_in) in storage
 * of its own and holds it until zext_entropy_drop. STORAGE OF THE PROGRAM'S
 * (zext.h) says where it may lie, what holds it beside the program and when
 * the storage is free: a config and a session hold a source, and nothing
 * else does. The table's drop(context), when it is not NULL, runs once, after
 * the last fill, when the last of them let go.
 */
#if defined(ZEXT_FEATURE_ENTROPY_SOURCE) && ZEXT_FEATURE_ENTROPY_SOURCE == 1
/* The bytes of storage an entropy source takes, wherever the storage starts,
 * written to out. Z_OK; ZEXT_ERR_NULL for a NULL out. Since revision
 * @abi-revision(storage-told-its-length). */
ZEXT_API z_result_t ZEXT_CALL zext_entropy_storage_size(size_t *out);

/* A source over the calls in entropy, which are copied, lying in the len bytes
 * at storage. this_ holds the null state on every error, and storage is then
 * not written. Z_OK; ZEXT_ERR_NULL for a NULL this_, storage or entropy, or a
 * NULL fill; Z_EINVAL for a struct_size short of the base, or a len
 * under what zext_entropy_storage_size answers; ZEXT_ERR_UNSUPPORTED for a
 * struct_size past this library's table whose bytes past it are not all zero.
 * Since revision @abi-revision(storage-told-its-length). */
ZEXT_API z_result_t ZEXT_CALL
zext_entropy_new_in(zext_owned_entropy_t *this_, void *storage, size_t len,
                    const zext_entropy_t *entropy);

/* The session opened from config draws its random bytes from entropy; a
 * second call replaces the first. The config holds a reference of its own.
 * Z_OK; ZEXT_ERR_NULL for a NULL config, a NULL source or the null state. */
ZEXT_API z_result_t ZEXT_CALL
zext_config_set_entropy(z_loaned_config_t *config,
                        const zext_loaned_entropy_t *entropy);

ZEXT_API const zext_loaned_entropy_t *ZEXT_CALL
zext_entropy_loan(const zext_owned_entropy_t *this_);
ZEXT_API zext_moved_entropy_t *ZEXT_CALL
zext_entropy_move(zext_owned_entropy_t *this_);
ZEXT_API void ZEXT_CALL zext_entropy_drop(zext_moved_entropy_t *this_);
ZEXT_API void ZEXT_CALL
zext_internal_entropy_null(zext_owned_entropy_t *this_);
ZEXT_API bool ZEXT_CALL
zext_internal_entropy_check(const zext_owned_entropy_t *this_);
#endif /* ZEXT_FEATURE_ENTROPY_SOURCE */

/* ================================================ function types
 *
 * The type of each function above, for a program that looks the function up in
 * a library it loads itself (GetProcAddress, dlsym): declared in every build,
 * as a type is. Since revision @abi-revision(zext-final-form). */
typedef z_result_t (ZEXT_CALL *zext_pfn_clock_source_register_t)(
    uint32_t *out_handle, zext_clock_read_fn *read,
    z_closure_drop_callback_t drop, void *context);
typedef z_result_t (ZEXT_CALL *zext_pfn_clock_source_unregister_t)(
    uint32_t handle);
typedef z_result_t (ZEXT_CALL *zext_pfn_clock_report_t)(
    zext_clock_event_t event);
typedef z_result_t (ZEXT_CALL *zext_pfn_event_emit_t)(uint8_t level,
                                                      zext_event_source_t source,
                                                      const uint64_t *args,
                                                      size_t arg_count);
typedef z_result_t (ZEXT_CALL *zext_pfn_event_read_t)(uint64_t *cursor,
                                                      zext_event_t *out,
                                                      uint64_t *args,
                                                      size_t args_capacity);
typedef z_result_t (ZEXT_CALL *zext_pfn_event_advance_t)(uint64_t upto);
typedef z_result_t (ZEXT_CALL *zext_pfn_event_get_dropped_t)(uint64_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_log_set_callback_t)(
    const zext_log_sink_t *sink);
typedef z_result_t (ZEXT_CALL *zext_pfn_log_set_level_t)(
    zext_log_level_t level);
typedef z_result_t (ZEXT_CALL *zext_pfn_supervision_set_callback_t)(
    zext_moved_closure_supervision_t *callback);
typedef z_result_t (ZEXT_CALL *zext_pfn_supervision_start_t)(
    uint8_t checkpoint, uint32_t timeout_ms);
typedef z_result_t (ZEXT_CALL *zext_pfn_supervision_feed_t)(
    uint8_t checkpoint);
typedef z_result_t (ZEXT_CALL *zext_pfn_supervision_stop_t)(
    uint8_t checkpoint);
typedef z_result_t (ZEXT_CALL *zext_pfn_supervision_check_t)(void);
typedef z_result_t (ZEXT_CALL *zext_pfn_supervision_get_healthy_t)(bool *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_supervision_get_state_t)(
    uint8_t checkpoint, zext_supervision_state_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_snapshot_set_source_t)(
    zext_snapshot_source_fn *read, z_closure_drop_callback_t drop,
    void *context);
typedef z_result_t (ZEXT_CALL *zext_pfn_snapshot_poll_t)(
    const z_loaned_session_t *session, bool *out_taken);
typedef size_t (ZEXT_CALL *zext_pfn_snapshot_get_size_t)(void);
typedef z_result_t (ZEXT_CALL *zext_pfn_snapshot_read_t)(uint8_t *out,
                                                         size_t capacity,
                                                         size_t *length);
typedef z_result_t (ZEXT_CALL *zext_pfn_time_base_storage_size_t)(size_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_time_base_new_in_t)(
    zext_owned_time_base_t *this_, void *storage, size_t len,
    const zext_time_base_t *time_base);
typedef z_result_t (ZEXT_CALL *zext_pfn_config_set_time_base_t)(
    z_loaned_config_t *config, const zext_loaned_time_base_t *time_base);
typedef z_result_t (ZEXT_CALL *zext_pfn_time_base_advanced_t)(
    const zext_loaned_time_base_t *time_base);
typedef const zext_loaned_time_base_t *(ZEXT_CALL *zext_pfn_time_base_loan_t)(
    const zext_owned_time_base_t *this_);
typedef zext_moved_time_base_t *(ZEXT_CALL *zext_pfn_time_base_move_t)(
    zext_owned_time_base_t *this_);
typedef void (ZEXT_CALL *zext_pfn_time_base_drop_t)(
    zext_moved_time_base_t *this_);
typedef void (ZEXT_CALL *zext_pfn_internal_time_base_null_t)(
    zext_owned_time_base_t *this_);
typedef bool (ZEXT_CALL *zext_pfn_internal_time_base_check_t)(
    const zext_owned_time_base_t *this_);
typedef z_result_t (ZEXT_CALL *zext_pfn_entropy_storage_size_t)(size_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_entropy_new_in_t)(
    zext_owned_entropy_t *this_, void *storage, size_t len,
    const zext_entropy_t *entropy);
typedef z_result_t (ZEXT_CALL *zext_pfn_config_set_entropy_t)(
    z_loaned_config_t *config, const zext_loaned_entropy_t *entropy);
typedef const zext_loaned_entropy_t *(ZEXT_CALL *zext_pfn_entropy_loan_t)(
    const zext_owned_entropy_t *this_);
typedef zext_moved_entropy_t *(ZEXT_CALL *zext_pfn_entropy_move_t)(
    zext_owned_entropy_t *this_);
typedef void (ZEXT_CALL *zext_pfn_entropy_drop_t)(
    zext_moved_entropy_t *this_);
typedef void (ZEXT_CALL *zext_pfn_internal_entropy_null_t)(
    zext_owned_entropy_t *this_);
typedef bool (ZEXT_CALL *zext_pfn_internal_entropy_check_t)(
    const zext_owned_entropy_t *this_);

#ifdef __cplusplus
}
#endif

#endif /* INCLUDE_ZEXT_NODE_H */
