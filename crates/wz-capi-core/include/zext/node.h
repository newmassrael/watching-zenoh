/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * zext/node.h -- the node's services: a clock the program registers, the event
 * log, the supervisor, the resource snapshot and a time base the program
 * supplies.
 *
 * Part of zext.h, whose opening comment states the rules every declaration
 * here follows; a program includes zext.h after zenoh-pico.h.
 */

#ifndef INCLUDE_ZEXT_NODE_H
#define INCLUDE_ZEXT_NODE_H

#include "api.h"
#include "errors.h"
#include "handles.h"

#ifdef __cplusplus
extern "C" {
#endif

/* A clock the program registers, which z_timestamp_new then stamps with in
 * place of the system clock: a disciplined hardware clock, or a time master
 * on the device's bus. Part of the unstable surface, and present only in a
 * build with the clock-source capability.
 *
 * The callback reads the time since the Unix epoch as whole seconds and the
 * nanoseconds within the second (below 1000000000). It returns 0 with both
 * written, or any other value when the clock cannot say what time it is: not
 * set, not yet synchronised, its bus silent. It is called from whichever
 * thread stamps, possibly several at once, and must be safe to call that way;
 * context must stay valid for as long as the source is registered. */
typedef int8_t ZEXT_CALL zext_clock_read_fn(void *context, uint64_t *secs,
                                            uint32_t *nanos);

/* Register a clock after those already registered: the first that can say
 * what time it is answers. If every registered clock is unable to, the library
 * knows no date, and z_timestamp_new fails; it does not fall back to the
 * system clock of a clock the program chose. out_handle receives the handle
 * zext_clock_source_unregister takes and may be NULL.
 *
 * Z_OK; ZEXT_ERR_NULL for a NULL callback; ZEXT_ERR_OVERFLOW when the build's
 * CLOCK_SOURCES are all taken. */
#if defined(WZ_FEATURE_CLOCK_SOURCE) && WZ_FEATURE_CLOCK_SOURCE == 1
ZEXT_API z_result_t ZEXT_CALL
zext_clock_source_register(zext_clock_read_fn *read, void *context,
                           uint32_t *out_handle);

/* Remove a clock registered earlier; the library then no longer calls the
 * callback. Z_EINVAL for a handle that is not registered. */
ZEXT_API z_result_t ZEXT_CALL zext_clock_source_unregister(uint32_t handle);
#endif

/* What the program tells the library about the registered clock. The library
 * cannot know whether the clock follows a reference; the program can. A build
 * whose clock-quality-stamping policy is trusted-only stamps no data until the
 * program has reported ZEXT_CLOCK_SYNC_ACQUIRED: an advanced publisher, every
 * sample of which carries a time, refuses its put and delete until then, and
 * nothing is sent. z_timestamp_new, a program reading the clock, is given its
 * time whatever its standing. */
typedef uint8_t zext_clock_event_t;
#define ZEXT_CLOCK_SYNC_ACQUIRED 0     /* it follows a reference */
#define ZEXT_CLOCK_SYNC_LOST 1         /* the reference is gone */
#define ZEXT_CLOCK_HOLDOVER_EXPIRED 2  /* the program's bound on running
                                            without a reference has passed */

/* Z_OK; Z_EINVAL for another value. Reporting what is already so is not
 * an error. */
#if defined(WZ_FEATURE_CLOCK_SOURCE) && WZ_FEATURE_CLOCK_SOURCE == 1
ZEXT_API z_result_t ZEXT_CALL zext_clock_report(zext_clock_event_t event);
#endif

/* The node's event log: a ring of fixed-size records that the library and the
 * program write events into and that a program reads back. An event is a
 * level, a source and up to EVENT_RECORD_ARGS integers (a build limit); it
 * carries no text, the format it is read with is a constant the reader holds,
 * keyed by the source. Part of the unstable surface, and present only in a
 * build with the event-ring capability.
 *
 * The log is one ring for the process. When it is full, the build's
 * event-ring-full policy says which event is given up: the oldest
 * (overwrite-oldest) or the new one (drop-newest). */

/* What a read found. */
#define ZEXT_EVENT_RECORD 0 /* an event */
#define ZEXT_EVENT_EMPTY 1  /* nothing newer than the cursor */
#define ZEXT_EVENT_LOST 2   /* events were overwritten before they were read;
                                 sequence is how many */

/* What the library itself writes into the log. A program numbers its own
 * sources and levels; the library's events carry level 255 and a source from
 * 0xFF00 up, so a program keeps its sources below ZEXT_EVENT_SOURCE_LIBRARY
 * and a reader that filters by level keeps 255 to see what the node says about
 * itself. A source is assigned once and never reused; the integers of each are
 * written beside it. */
#define ZEXT_EVENT_LEVEL_LIBRARY 255
#define ZEXT_EVENT_SOURCE_LIBRARY 0xFF00
/* A supervised checkpoint missed its deadline (a build with the supervision
 * capability too). One integer: the checkpoint's number. */
#define ZEXT_EVENT_SOURCE_SUPERVISION_EXPIRED 0xFF00
/* A listener of a tls/ link took a connection and ended it without a stream
 * (the cooperative engine with the secure channel). Two integers: why, and the
 * channel's own code. This is how a program sees that the arena or the key
 * store had no room for a handshake, which a peer sees only as a closed
 * connection. */
#define ZEXT_EVENT_SOURCE_TLS_HANDSHAKE_DROPPED 0xFF01
#define ZEXT_EVENT_TLS_DROP_STALLED 0 /* a peer that stalled past the accept
                                           budget; the code is 0 */
#define ZEXT_EVENT_TLS_DROP_NO_ROOM 1 /* the arena or the key store had no
                                           room; the code is the channel's */
#define ZEXT_EVENT_TLS_DROP_OTHER 2   /* any other failure, or a peer the
                                           policy refused; the code is the
                                           channel's, 0 where it has none */
/* An instance key reported the samples it dropped (a build with the
 * instance-key capability too; see zext_instance_keyer_new). Three integers:
 * why the latest of them was dropped, which key field, and how many were
 * dropped since the last report. */
#define ZEXT_EVENT_SOURCE_INSTANCE_KEY_DROPPED 0xFF02
#define ZEXT_EVENT_INSTANCE_KEY_UNDECODABLE 0 /* the payload is not a message
                                                   of the schema */
#define ZEXT_EVENT_INSTANCE_KEY_ABSENT 1      /* a key field with presence is
                                                   absent */
#define ZEXT_EVENT_INSTANCE_KEY_NOT_LISTED 2  /* a key value is in no list */

typedef struct zext_event_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  uint8_t kind;      /* ZEXT_EVENT_RECORD, _EMPTY or _LOST */
  uint8_t level;     /* how serious, in the program's own scale */
  uint8_t arg_count; /* how many integers the event carries */
  uint8_t reserved;
  uint16_t source;   /* what said it, in the program's own numbering */
  uint16_t reserved2;
  uint64_t sequence; /* the event's number in the log; for _LOST, how many are
                        gone */
  uint64_t timestamp; /* an NTP64 word, 0 where the clock did not know the
                         date */
} zext_event_t;

/* Write an event. args is arg_count integers (NULL when 0); the log keeps as
 * many as the build allows. The time is the clock's now: the clocks the
 * program registered, or the system clock.
 *
 * Z_OK; ZEXT_ERR_OVERFLOW when a full log under drop-newest refused the event (it
 * is counted); ZEXT_ERR_NULL for a NULL args with a count. */
#if defined(WZ_FEATURE_EVENT_RING) && WZ_FEATURE_EVENT_RING == 1
ZEXT_API z_result_t ZEXT_CALL zext_event_emit(uint8_t level, uint16_t source,
                                              const uint64_t *args,
                                              size_t arg_count);

/* Read the event at *cursor, the number the program reads next (0 at the
 * start); it moves past the event read, or past the events that were lost. out
 * receives the result, and the event's integers go to args, up to
 * args_capacity of them (args may be NULL when that is 0). Any number of
 * programs read the same log, each with a cursor of its own. Z_OK;
 * ZEXT_ERR_NULL for a NULL cursor or out. */
ZEXT_API z_result_t ZEXT_CALL zext_event_read(uint64_t *cursor,
                                              zext_event_t *out, uint64_t *args,
                                              size_t args_capacity);

/* Say that every event before sequence number upto has been read and may be
 * overwritten. Only forward. Under overwrite-oldest nothing waits for it; under
 * drop-newest it is what makes room. */
ZEXT_API z_result_t ZEXT_CALL zext_event_release(uint64_t upto);

/* How many events a full log refused under drop-newest. */
ZEXT_API uint32_t ZEXT_CALL zext_event_dropped(void);
#endif /* WZ_FEATURE_EVENT_RING */

/* The node's supervisor: checkpoints a program feeds, each with a deadline, and
 * a hook that runs once for a checkpoint that missed its deadline. Part of the
 * unstable surface, and present only in a build with the supervision
 * capability. How many checkpoints there are is a limit of the process's
 * runtime (SUPERVISION_CHECKPOINTS, zext_runtime_limits_document), at most
 * the build's, numbered from 0.
 *
 * A program that must keep making progress starts a checkpoint with a timeout
 * and feeds it on every pass, and calls zext_supervision_check on its own
 * cadence: the library holds no thread and no timer. The supervisor is healthy
 * only while every checkpoint that is supervised has been fed in time, so a
 * node that feeds a hardware watchdog feeds it when zext_supervision_healthy
 * is 1, and from nowhere else. Time is milliseconds on the monotonic clock. */

/* The program's expiry hook. It runs on the thread that called
 * zext_supervision_check, with no lock of the library held, so it may call
 * any of these functions. */
typedef void ZEXT_CALL zext_supervision_hook_fn(void *context,
                                                uint8_t checkpoint);

/* The state of a checkpoint. */
#define ZEXT_SUPERVISION_DISARMED 0 /* not supervised */
#define ZEXT_SUPERVISION_ARMED 1    /* supervised, and fed in time */
#define ZEXT_SUPERVISION_EXPIRING 2 /* its hook is running */
#define ZEXT_SUPERVISION_EXPIRED 3  /* its hook has run */
#define ZEXT_SUPERVISION_NO_SUCH_CHECKPOINT 255

/* Set the hook, or clear it with NULL. With none set, an expired checkpoint is
 * still marked expired and makes the supervisor unhealthy. The hook must be safe
 * to call from the thread that calls zext_supervision_check, and context must
 * stay valid, for as long as it is set. Z_OK. */
#if defined(WZ_FEATURE_SUPERVISION) && WZ_FEATURE_SUPERVISION == 1
ZEXT_API z_result_t ZEXT_CALL
zext_supervision_set_hook(zext_supervision_hook_fn *hook, void *context);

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

/* Stop supervising a checkpoint. Z_OK; ZEXT_ERR_GENERIC when its hook is running:
 * it does not stop until the hook returns; Z_EINVAL for a checkpoint the
 * process does not watch. */
ZEXT_API z_result_t ZEXT_CALL zext_supervision_stop(uint8_t checkpoint);

/* Look at every supervised checkpoint now and run the hook once for each whose
 * deadline has passed. Z_OK. */
ZEXT_API z_result_t ZEXT_CALL zext_supervision_check(void);

/* 1 when at least one checkpoint is supervised and every supervised one is
 * armed, 0 otherwise. Nothing under watch is not healthy. */
ZEXT_API uint8_t ZEXT_CALL zext_supervision_healthy(void);

/* The state of a checkpoint, one of the values above. */
ZEXT_API uint8_t ZEXT_CALL zext_supervision_state(uint8_t checkpoint);
#endif /* WZ_FEATURE_SUPERVISION */

/* The node's resource snapshot: a fixed-layout, versioned record of the CPU
 * use, the heap and the tasks the platform reports, and of how the messages the
 * session received were spaced. Part of the unstable surface, and present only
 * in a build with the resource-snapshot capability.
 *
 * The platform is the program's: it sets a source that answers what it can, and
 * a part it cannot answer is marked unavailable in the record, not read as zero.
 * The library holds no thread and no timer: the program calls
 * zext_snapshot_poll on its own cadence, which takes a snapshot when the
 * build's period (SNAPSHOT_PERIOD_MS) has passed since the last, and
 * zext_snapshot_read copies the latest out as bytes. */

/* What the source writes: the readings it has, and which of them it has. A
 * field whose bit in available is clear is not read, whatever the source left in
 * it. The library hands the source the struct with struct_size set to its bytes,
 * every field zeroed, and the source writes no byte past struct_size: a field is
 * only ever added at the end, so a source compiled before it leaves it
 * unanswered. */
#define ZEXT_SNAPSHOT_HAS_CPU 1
#define ZEXT_SNAPSHOT_HAS_HEAP 2
#define ZEXT_SNAPSHOT_HAS_TASKS 4

typedef struct zext_resource_reading_t {
  size_t struct_size;    /* set by the library; see above */
  uint8_t available;     /* the ZEXT_SNAPSHOT_HAS_* bits */
  uint8_t reserved;
  uint16_t cpu_permille; /* busy share since the last reading, in thousandths */
  uint16_t tasks;        /* how many tasks the node runs */
  uint16_t reserved2;
  uint64_t heap_in_use;     /* bytes on the heap in use now */
  uint64_t heap_high_water; /* the most bytes there have been in use */
} zext_resource_reading_t;

/* The program's source: fills out and returns 0, or returns anything else when
 * it cannot answer at all, which takes the snapshot with no part available. It
 * runs on the thread that called zext_snapshot_poll, with no lock of the
 * library held, so it may call any of these functions. */
typedef int8_t ZEXT_CALL zext_snapshot_source_fn(void *context,
                                                 zext_resource_reading_t *out);

/* Set the source, or clear it with NULL. With none set, a snapshot is still
 * taken, with the message counts and no part of the platform's. The source must
 * be safe to call from the thread that calls zext_snapshot_poll, and context
 * must stay valid, for as long as it is set. Z_OK. */
#if defined(WZ_FEATURE_RESOURCE_SNAPSHOT) && WZ_FEATURE_RESOURCE_SNAPSHOT == 1
ZEXT_API z_result_t ZEXT_CALL
zext_snapshot_set_source(zext_snapshot_source_fn *read, void *context);

/* Take a snapshot if the build's period has passed since the last, of the
 * session's received messages and whatever the source answers. 1 when one was
 * taken, 0 when none was due, ZEXT_ERR_NULL for a null or spent session. The first
 * call takes one. */
ZEXT_API z_result_t ZEXT_CALL
zext_snapshot_poll(const z_loaned_session_t *session);

/* How many bytes zext_snapshot_read writes: the size of this build's record,
 * which grows with SNAPSHOT_HISTOGRAM_BUCKETS. */
ZEXT_API size_t ZEXT_CALL zext_snapshot_size(void);

/* Copy the latest snapshot into out, which has room for capacity bytes, and
 * write its length to length. The record is little-endian and starts with its
 * own layout version and size, so a reader of an older build can tell a newer
 * one. Z_OK; ZEXT_ERR_GENERIC before the first snapshot; ZEXT_ERR_OVERFLOW when
 * capacity is less than zext_snapshot_size; ZEXT_ERR_NULL for a null out or
 * length. */
ZEXT_API z_result_t ZEXT_CALL zext_snapshot_read(uint8_t *out, size_t capacity,
                                                 size_t *length);
#endif /* WZ_FEATURE_RESOURCE_SNAPSHOT */

/* ================================================ a time base the program supplies
 *
 * The clock the timers of a session run on, in place of the system's
 * monotonic clock: a program that runs its sessions on a time of its own (a
 * network simulator's, paused, or faster or slower than the wall clock) hands
 * the library a read of that time, and a session opened from a config given
 * it times its lease, its keep-alive, its handshake and its other deadlines
 * by it. A deadline then passes when the program's time passes it, however
 * long the wall clock has run. Part of the unstable surface, and present only
 * in a build with the time-base capability.
 *
 * THE READ. now_ns(context) answers the program's time in nanoseconds since
 * an epoch of its choosing. It is called from whichever thread reads a
 * session's clock, possibly several at once, and must be safe to call that
 * way; it must not drop the time base. A reading below one already given is
 * read as the one already given: the time never goes back.
 *
 * TELLING THE LIBRARY THE TIME MOVED. A cooperative build reads the time at
 * each step the program has it take (zp_read, zp_spin_once, a pass of the
 * read task), so a deadline the program's time has passed is acted on at the
 * next step. A build whose sessions wait on threads of their own ends such a
 * wait only when the program says its time has moved on:
 * zext_time_base_advanced. Call it each time the time moves on, whichever
 * build the program links.
 *
 * WHO OWNS WHAT. The program makes the time base (zext_time_base_new) and
 * holds it. A config given it holds a reference, and so does a session opened
 * from that config, for as long as the session runs; the program's own
 * reference goes with zext_time_base_drop. The program's drop(context),
 * when it is not NULL, runs once, after the last read, when the last
 * reference goes.
 */

/* The time base's types (zext_time_base_t and its owned, loaned and moved
 * forms) are declared in zext/handles.h. */

/* A time base over the calls in time_base, which are copied. this_ holds the
 * null state on every error. Z_OK; ZEXT_ERR_NULL for a NULL this_ or time_base,
 * or a NULL now_ns; Z_EINVAL for a struct_size short of the end of now_ns;
 * ZEXT_ERR_UNSUPPORTED for a struct_size past this library's table whose
 * bytes past it are not all zero. */
#if defined(WZ_FEATURE_TIME_BASE) && WZ_FEATURE_TIME_BASE == 1
ZEXT_API z_result_t ZEXT_CALL
zext_time_base_new(zext_owned_time_base_t *this_,
                   const zext_time_base_t *time_base);

/* The session opened from config times its deadlines by time_base; a second
 * call replaces the first. The config holds a reference of its own. Z_OK;
 * ZEXT_ERR_NULL for a NULL config, a NULL time base or the null state. */
ZEXT_API z_result_t ZEXT_CALL
zext_config_time_base(z_loaned_config_t *config,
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
#endif /* WZ_FEATURE_TIME_BASE */

#ifdef __cplusplus
}
#endif

#endif /* INCLUDE_ZEXT_NODE_H */