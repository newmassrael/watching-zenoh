/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * This header -- the C doors this library has and the upstream libraries do not.
 *
 * The drop-in headers declare upstream's functions only, drop-in and extension being
 * separate namespaces: a program that includes a drop-in header and not this one is
 * portable to the upstream library. Every function of this library's own is `zext_*` and
 * declared here, so a program that needs one says so by including this file, and the
 * compiler tells it what is not portable.
 *
 * Include the drop-in header of the library first; the declarations here use its types.
 *
 * A door of a capability a build may leave out is declared under the macro
 * the build's config.h states that capability with (WZ_FEATURE_*, or one of
 * zenoh-pico's Z_FEATURE_* switches), so the header declares what the library
 * it is installed with exports: a call of a door that library does not have
 * fails to compile rather than to link. Only the functions are guarded; the
 * types and constants they take stay declared in every build, so leaving a
 * capability out removes functions and changes no type.
 *
 * SIZED STRUCTS. Each struct a door writes into the program's memory, and the
 * counts and the tables of calls the doors read from it, starts with size_t
 * struct_size, which the program sets to the sizeof of the struct it was
 * compiled with. A field is only ever added at the end of its struct. A door
 * writes no byte past struct_size and sets struct_size to the bytes it wrote;
 * it reads no field past struct_size, reading such a field as 0 (a call as
 * NULL); it refuses a struct_size short of the struct's base (the struct as it
 * was when it took its size, or as its own text says) with Z_EINVAL, writing
 * nothing; and it refuses a struct read from the program that is longer than
 * the library's and sets a byte past it with ZEXT_ERR_UNSUPPORTED.
 *
 * An options struct's *_default writes the library's defaults no further than
 * struct_size, leaving struct_size and the program's bytes past the library's
 * struct as they were, and writes nothing for a struct_size short of the
 * base: zero the struct and set struct_size before asking for the defaults,
 * e.g. zext_e2e_sender_options_t o = {.struct_size = sizeof o}; so a field
 * this library does not have reads as unset. A door that takes options reads
 * them under the rule above.
 */

#ifndef ZEXT_H
#define ZEXT_H

/* Every door has C linkage, so a C++ program links the names the library
 * exports, as zenoh-pico's own headers declare its functions. */
#ifdef __cplusplus
extern "C" {
#endif

/* What an open of this config would ask of the operating system, as ONE
 * JSON object with the keys of the target-build manifest:
 *
 *     {"requires": [...], "may_require": [...] or null, "unknown": [...]}
 *
 * requires is what every run of the config cannot go on without;
 * may_require is the rest a run may ask for, null when part of it has no
 * facility name, and unknown says why. The words are the manifest's
 * facility vocabulary. The config is read as z_open reads it, and is not
 * consumed. Part of the unstable surface, in a library built with the
 * device-requires capability (on in a build that names nothing, off in
 * the zenoh-pico preset), which implies the unstable API.
 *
 * Z_OK with the object, or the code z_open would refuse the config with,
 * the string then naming the reason. */
#if defined(WZ_FEATURE_DEVICE_REQUIRES) && WZ_FEATURE_DEVICE_REQUIRES == 1
z_result_t zext_config_device_requires(const z_loaned_config_t *config,
                                         z_owned_string_t *out_requirement);
#endif

/* The policies of the session z_open opens from this config, stated from
 * code. The open composes them, lowest first: the build defaults, the
 * profile (zext_config_profile's, else the document's), the document's
 * zext/policies, then zext_config_policy's statements. The first two doors
 * are in a build with the config-policy capability (on in a build that
 * names nothing, off in the zenoh-pico preset, whose sessions run under the
 * build's policies and limits), zext_config_document in a build with the
 * config-document capability (it links a JSON5 reader); a build whose
 * domain of a policy holds one value refuses every other value of it.
 *
 * Each call is checked at once against the build, as the open will compose
 * it: a policy, value or profile the build does not have, a value the
 * build's domain leaves out, a policy only the build decides, a document
 * whose zext member has a refused shape, and a document that states the
 * zext member under the name it had before, answer
 * _Z_ERR_CONFIG_INVALID_VALUE and leave the config as it was. A null
 * argument answers _Z_ERR_NULL.
 *
 * zext_config_policy states that `policy` takes `value` (both by the
 * declaration's ids); a second statement of the policy replaces the first.
 * zext_config_profile names the profile the session starts from, in place
 * of the one the document names. zext_config_document hands the config a
 * zenoh JSON5 document of which only the zext member is read, so the document
 * a zenoh-c program opens with configures these policies alike; a second
 * call replaces the first. In a build with the shared-key-ids capability the
 * member's zext/key-ids states the key ids every node shares (dictionary, a
 * list of { id, key }, and links, a list of { locator, form }), under what
 * zext_config_key_ids and zext_config_key_wire_form_for state; a build
 * without it refuses zext/key-ids, and a refused part of it refuses the
 * document, as a refused policy does. The member's zext/limits states the
 * limits of the session by their ids, each a whole number or "unbounded";
 * a limit the build does not have, a limit only the build decides, a limit
 * of a runtime and a value the build's domain leaves out refuse the
 * document, and the session opens under the limits it states. The
 * member's zext/version states the version of the document's format, 1,
 * and any other refuses the document. Its zext/transport states what the
 * links of the session open on: "system", the system's sockets, as when it
 * is not stated, or "application", the transport zext_config_transport
 * hands the config; z_open refuses with _Z_ERR_CONFIG_INVALID_VALUE a
 * config whose document states "application" and that was handed none, and
 * a library without the app-transport capability refuses the document. Its
 * zext/owned-address states the node's own IPv4 address ("192.0.2.7"),
 * which heads the zid the session derives under zid-derivation =
 * address-ports in place of the address of a listener, so a session that
 * only dials derives one; text that is no IPv4 address of a node refuses
 * the document. z_open refuses with ZEXT_ERR_NO_OWNED_ADDRESS a config
 * whose zid is derived so (the fixed-keys profile states it) and that states
 * no zext/owned-address, no listener and no zid, before anything is dialled
 * or bound; a listener whose address names no node is refused the same way
 * by the cooperative engine. In a build with the switch-doors capability its
 * zext/entity-links states the rows zext_config_entity_links is lent (see
 * there); a build without it refuses the member. */
#if defined(WZ_FEATURE_CONFIG_POLICY) && WZ_FEATURE_CONFIG_POLICY == 1
z_result_t zext_config_policy(z_loaned_config_t *config, const char *policy,
                                const char *value);
z_result_t zext_config_profile(z_loaned_config_t *config,
                                 const char *profile);
#endif
#if defined(WZ_FEATURE_CONFIG_DOCUMENT) && WZ_FEATURE_CONFIG_DOCUMENT == 1
z_result_t zext_config_document(z_loaned_config_t *config,
                                  const char *json5);
#endif

/* The config key (zp_config_insert) whose value states the limits of the
 * session the pico ABI's z_open opens from the config, in a build with the
 * config-limits capability. The zenoh-pico preset leaves it out: such a
 * library holds the key as zenoh-pico holds a key it does not know, the
 * insert recording it and the open reading none of it, and opens each table
 * of every session at the bound below, what a statement could have raised it
 * to. With the capability, a session opens its tables at a few, the
 * counts zenoh-pico's parity examples declare, and takes no memory after its
 * open; a program that holds more names them here before it opens, e.g.
 * "MAX_SUBSCRIPTIONS=4,MAX_PUBLISHERS=2": NAME=count items separated by
 * commas, each NAME a session limit's id, a later item over an earlier one.
 * The build's value of each limit is its bound. An item that is not
 * NAME=count, a name that is no session limit, a count the build's domain
 * leaves out and a count past the bound answer _Z_ERR_CONFIG_INVALID_VALUE,
 * at the insert and at the open, and the config keeps its earlier value. A
 * declaration past what the session opened with is refused as one that
 * finds no memory is. Where the library has process pools, NAME may also be
 * a held value of the process (HELD_SAMPLES, HELD_REPLIES, HELD_QUERIES,
 * HELD_ENCODINGS, HELD_HELLOS, HELD_SMALL_PAYLOAD_BLOCKS,
 * HELD_MEDIUM_PAYLOAD_BLOCKS, HELD_LARGE_PAYLOAD_BLOCKS): the process's first
 * open reserves those pools at the counts its config states, each up to the
 * build's value, and fixes them; a later open that states more of one is
 * refused with _Z_ERR_SYSTEM_OUT_OF_MEMORY. */
#define ZEXT_CONFIG_LIMITS_KEY ((uint8_t)0xC0)

/* The limits of the process's runtime, from a zenoh JSON5 document of which
 * only the zext member's zext/limits is read: the limits of the machines the
 * process makes apart from any session, its supervisor
 * (SUPERVISION_CHECKPOINTS), its message catalogs (MESSAGE_CATALOG_ENTRIES)
 * and its reception supervisors (E2E_SUPERVISED_STREAMS). Each is at most the
 * build's value, which sizes what the build reserves; a limit the document
 * does not state keeps the build's value, and a second call replaces the
 * first. In a build with the config-document capability.
 *
 * ORDER. The process's first such machine takes the limits: the first call
 * of a zext_supervision_* function, zext_stream_supervisor_new or
 * zext_message_catalog_new. A program states them before that call; a call
 * of this function after it answers Z_EINVAL and the process keeps the
 * limits it took.
 *
 * Text that is no JSON5 object, a document nested deeper than
 * CONFIG_DOCUMENT_DEPTH (the outermost object being 1), as
 * zext_config_document refuses one, a zext member of a refused shape, the
 * zext member under its former name, a profile, a policy, key ids, a limit
 * of a session, a limit
 * the build does not have or decides alone, and a value the build's domain
 * leaves out or that is over the build's value answer
 * _Z_ERR_CONFIG_INVALID_VALUE, whenever the call comes, and change nothing;
 * a NULL json5 answers _Z_ERR_NULL. */
#if defined(WZ_FEATURE_CONFIG_DOCUMENT) && WZ_FEATURE_CONFIG_DOCUMENT == 1
z_result_t zext_runtime_limits_document(const char *json5);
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
typedef int8_t zext_clock_read_fn(void *context, uint64_t *secs,
                                    uint32_t *nanos);

/* Register a clock after those already registered: the first that can say
 * what time it is answers. If every registered clock is unable to, the library
 * knows no date, and z_timestamp_new fails; it does not fall back to the
 * system clock of a clock the program chose. out_handle receives the handle
 * zext_clock_source_unregister takes and may be NULL.
 *
 * Z_OK; Z_ERR_NULL for a NULL callback; Z_ERR_OVERFLOW when the build's
 * CLOCK_SOURCES are all taken. */
#if defined(WZ_FEATURE_CLOCK_SOURCE) && WZ_FEATURE_CLOCK_SOURCE == 1
z_result_t zext_clock_source_register(zext_clock_read_fn *read,
                                        void *context, uint32_t *out_handle);

/* Remove a clock registered earlier; the library then no longer calls the
 * callback. Z_ERR_INVALID for a handle that is not registered. */
z_result_t zext_clock_source_unregister(uint32_t handle);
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

/* Z_OK; Z_ERR_INVALID for another value. Reporting what is already so is not
 * an error. */
#if defined(WZ_FEATURE_CLOCK_SOURCE) && WZ_FEATURE_CLOCK_SOURCE == 1
z_result_t zext_clock_report(zext_clock_event_t event);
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
 * Z_OK; Z_ERR_OVERFLOW when a full log under drop-newest refused the event (it
 * is counted); Z_ERR_NULL for a NULL args with a count. */
#if defined(WZ_FEATURE_EVENT_RING) && WZ_FEATURE_EVENT_RING == 1
z_result_t zext_event_emit(uint8_t level, uint16_t source,
                             const uint64_t *args, size_t arg_count);

/* Read the event at *cursor, the number the program reads next (0 at the
 * start); it moves past the event read, or past the events that were lost. out
 * receives the result, and the event's integers go to args, up to
 * args_capacity of them (args may be NULL when that is 0). Any number of
 * programs read the same log, each with a cursor of its own. Z_OK;
 * Z_ERR_NULL for a NULL cursor or out. */
z_result_t zext_event_read(uint64_t *cursor, zext_event_t *out,
                             uint64_t *args, size_t args_capacity);

/* Say that every event before sequence number upto has been read and may be
 * overwritten. Only forward. Under overwrite-oldest nothing waits for it; under
 * drop-newest it is what makes room. */
z_result_t zext_event_release(uint64_t upto);

/* How many events a full log refused under drop-newest. */
uint32_t zext_event_dropped(void);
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
typedef void zext_supervision_hook_fn(void *context, uint8_t checkpoint);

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
z_result_t zext_supervision_set_hook(zext_supervision_hook_fn *hook,
                                       void *context);

/* Begin supervising a checkpoint, with a deadline timeout_ms after now and
 * after each feed. A checkpoint already supervised is left as it is. Z_OK;
 * Z_ERR_INVALID for a checkpoint the process does not watch, or a timeout of
 * 0 or past 2147483647. */
z_result_t zext_supervision_start(uint8_t checkpoint, uint32_t timeout_ms);

/* The program made progress: start the checkpoint's deadline again. A
 * checkpoint that is not armed ignores it, so a feed after an expiry does not
 * hide it (the build's supervision-after-expiry policy can have such a feed
 * supervise the checkpoint again). Z_OK; Z_ERR_INVALID for a checkpoint the
 * process does not watch. */
z_result_t zext_supervision_feed(uint8_t checkpoint);

/* Stop supervising a checkpoint. Z_OK; Z_ERR_GENERIC when its hook is running:
 * it does not stop until the hook returns; Z_ERR_INVALID for a checkpoint the
 * process does not watch. */
z_result_t zext_supervision_stop(uint8_t checkpoint);

/* Look at every supervised checkpoint now and run the hook once for each whose
 * deadline has passed. Z_OK. */
z_result_t zext_supervision_check(void);

/* 1 when at least one checkpoint is supervised and every supervised one is
 * armed, 0 otherwise. Nothing under watch is not healthy. */
uint8_t zext_supervision_healthy(void);

/* The state of a checkpoint, one of the values above. */
uint8_t zext_supervision_state(uint8_t checkpoint);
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
typedef int8_t zext_snapshot_source_fn(void *context,
                                         zext_resource_reading_t *out);

/* Set the source, or clear it with NULL. With none set, a snapshot is still
 * taken, with the message counts and no part of the platform's. The source must
 * be safe to call from the thread that calls zext_snapshot_poll, and context
 * must stay valid, for as long as it is set. Z_OK. */
#if defined(WZ_FEATURE_RESOURCE_SNAPSHOT) && WZ_FEATURE_RESOURCE_SNAPSHOT == 1
z_result_t zext_snapshot_set_source(zext_snapshot_source_fn *read,
                                      void *context);

/* Take a snapshot if the build's period has passed since the last, of the
 * session's received messages and whatever the source answers. 1 when one was
 * taken, 0 when none was due, Z_ERR_NULL for a null or spent session. The first
 * call takes one. */
z_result_t zext_snapshot_poll(const z_loaned_session_t *session);

/* How many bytes zext_snapshot_read writes: the size of this build's record,
 * which grows with SNAPSHOT_HISTOGRAM_BUCKETS. */
size_t zext_snapshot_size(void);

/* Copy the latest snapshot into out, which has room for capacity bytes, and
 * write its length to length. The record is little-endian and starts with its
 * own layout version and size, so a reader of an older build can tell a newer
 * one. Z_OK; Z_ERR_GENERIC before the first snapshot; Z_ERR_OVERFLOW when
 * capacity is less than zext_snapshot_size; Z_ERR_NULL for a null out or
 * length. */
z_result_t zext_snapshot_read(uint8_t *out, size_t capacity, size_t *length);
#endif /* WZ_FEATURE_RESOURCE_SNAPSHOT */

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
 * does nothing. The doors that use it take the loan. A refusal string, when
 * one is written, is the program's to drop with z_string_drop.
 *
 * THREADS. One sender may be called from several threads: a message's pieces
 * are written and handed on under one lock, so two messages on one sender never
 * interleave. A split callback runs on the calling thread, inside that lock, so
 * it must not call its own sender. */

typedef uint8_t zext_segment_rollover_t;
#define ZEXT_SEGMENT_ROLLOVER_REFUSE 0  /* refuse the next message */
#define ZEXT_SEGMENT_ROLLOVER_RESTART 1 /* go back to first_transfer */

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

/* What a split hands each piece to. piece is valid only during the call.
 * Anything but Z_OK stops the split, which returns it. */
typedef z_result_t zext_segment_piece_fn(void *context, const uint8_t *piece,
                                           size_t len);

/* A sender for the profile profile_json describes, with the program's fields in
 * values_json, whose first message carries first_transfer. this_ holds the null
 * state on every error. refusal may be NULL; when it is not, it holds the null
 * state on success and, on _Z_ERR_CONFIG_INVALID_VALUE (-89), the reason,
 * beginning "profile" or "values" and naming the place.
 *
 * Z_OK; Z_ERR_NULL for a NULL this_, profile_json or values_json; Z_EINVAL
 * (-75) for text that is not UTF-8 or an unknown rollover;
 * _Z_ERR_CONFIG_INVALID_VALUE (-89) for a profile or values text that is
 * refused. */
#if defined(WZ_FEATURE_SEGMENT_SENDER) && WZ_FEATURE_SEGMENT_SENDER == 1
z_result_t zext_segment_sender_new(zext_owned_segment_sender_t *this_,
                                     const char *profile_json,
                                     const char *values_json,
                                     uint64_t first_transfer,
                                     zext_segment_rollover_t rollover,
                                     z_owned_string_t *refusal);

/* Fill in the default put options: no timestamp. */
void zext_segment_put_options_default(zext_segment_put_options_t *this_);

/* Cut message into chunks of chunk_bytes and put each piece on publisher, in
 * order (options may be NULL). result and refusal may be NULL.
 *
 * Z_OK when every piece was put; Z_EINVAL (-75) when the message was refused
 * before any piece (empty, longer than the profile admits, a chunk size of 0, a
 * value that does not fit its field, the number spent), refusal saying why and
 * no number used; the failing put's code, after result->sent pieces, when one
 * failed (the number is used); Z_ERR_NULL for a NULL or dropped sender, a NULL
 * publisher, or a NULL message with a length. */
z_result_t zext_segment_sender_put(
    const zext_loaned_segment_sender_t *this_,
    const z_loaned_publisher_t *publisher, const uint8_t *message, size_t len,
    size_t chunk_bytes, const zext_segment_put_options_t *options,
    zext_segment_result_t *result, z_owned_string_t *refusal);

/* As zext_segment_sender_put, but each piece, header and chunk, is handed to
 * emit with context instead of put: for a program that sends the pieces some
 * other way, as the replies of a query for instance. Returns what emit returned
 * when it stopped the split; Z_ERR_NULL for a NULL emit. */
z_result_t zext_segment_sender_split(
    const zext_loaned_segment_sender_t *this_, const uint8_t *message,
    size_t len, size_t chunk_bytes, zext_segment_piece_fn *emit,
    void *context, zext_segment_result_t *result, z_owned_string_t *refusal);

/* The number the next message carries. false, and nothing written, when the
 * largest was sent and the sender does not restart, or for a NULL argument or
 * a dropped sender. */
bool zext_segment_sender_next(const zext_loaned_segment_sender_t *this_,
                                uint64_t *out);

/* Make value the number the next message carries. A value past the transfer
 * field's width is refused by the next message, as a first number is. Z_OK;
 * Z_ERR_NULL for a NULL or dropped sender. */
z_result_t zext_segment_sender_set(const zext_loaned_segment_sender_t *this_,
                                     uint64_t value);

const zext_loaned_segment_sender_t *zext_segment_sender_loan(
    const zext_owned_segment_sender_t *this_);
zext_moved_segment_sender_t *zext_segment_sender_move(
    zext_owned_segment_sender_t *this_);
void zext_segment_sender_drop(zext_moved_segment_sender_t *this_);
void zext_internal_segment_sender_null(zext_owned_segment_sender_t *this_);
bool zext_internal_segment_sender_check(
    const zext_owned_segment_sender_t *this_);
#endif /* WZ_FEATURE_SEGMENT_SENDER */

/* Reception supervision per stream: whether each periodic stream a program
 * receives keeps arriving. Part of the unstable surface, and present only in a
 * build with the e2e-supervision capability.
 *
 * A stream is one message, of one instance, from one sender. The program adds
 * each with its period and a factor, and its deadline is their product: a
 * stream not received for longer than that is LOST. A loss is told once to the
 * program's callback (an edge, not a level), and the stream's error count and
 * the node's each go up by one, stopping at 255.
 *
 * WHEN ANYTHING IS JUDGED. Nothing is judged until start_delay_ms has passed
 * since the first poll that had a clock, and then only while the program's
 * condition holds (zext_stream_supervisor_set_condition; it holds until the
 * program says otherwise). Each time the two come to hold together, every
 * stream that can time out has its deadline counted again from that poll and
 * every error count is reset to 0, so a stream that never arrived is lost one
 * deadline after the activation. An awaited stream can time out from the
 * start; one that is not is supervised from its first reception. A poll
 * without a clock judges nothing and the next poll with one activates again.
 *
 * ABSENT SENDERS. A sender the program marks absent has none of its streams
 * judged, and a loss one was in is withdrawn without being told, until it is
 * marked present again, which counts their deadlines from that moment. The
 * sender is a number of the program's own, given with each stream.
 *
 * STORAGE. The table is the program's: an array of zext_stream_slot_t, one
 * per stream, and under the build's e2e-supervision-notify policy last-value a
 * byte area of one cell per slot, where the last payload of each stream is
 * kept for the loss to hand back. The supervisor writes both when it is made
 * and owns them until it is dropped. How many streams one supervisor holds is
 * at most the process's E2E_SUPERVISED_STREAMS
 * (zext_runtime_limits_document), itself at most the build's.
 *
 * TIME is milliseconds in 32 bits that wrap: the program's clock, given at
 * creation, or the library's monotonic clock when it gives none.
 *
 * THE POLL is the program's to call on its own cadence, which is how a
 * single-threaded program and the cooperative engine drive it; a build with
 * tasks can have the library poll on a task of its own.
 *
 * THREADS. One supervisor may be called from several threads, each door under
 * its lock. The clock and the callback run inside that lock on the thread that
 * polls, so neither may call a door of its own supervisor. */

/* One row of the program's table, owned by the supervisor while it lives. Its
 * size is fixed with this header, as an array of rows the program allocates
 * is strided by it: a library that needs more per row takes a new type. */
typedef struct zext_stream_slot_t {
  uint32_t _opaque[5];
} zext_stream_slot_t;

/* The program's clock: writes the milliseconds of a monotonic source and
 * returns 0, or returns anything else when it cannot say what time it is. */
typedef int8_t zext_stream_clock_fn(void *context, uint32_t *now_ms);

/* One loss, as the callback reads it: 40 bytes on a 64-bit target, 24 on a
 * 32-bit one. It and the value it points to are valid only for the call. */
typedef struct zext_stream_loss_t {
  size_t struct_size;   /* the bytes the library filled (THE STRUCTS A
                           CALLBACK IS HANDED, at zext_decl_event_t) */
  uint32_t stream;      /* the number zext_stream_supervisor_add gave it */
  uint32_t sender;      /* the sender it was added with */
  uint8_t errors;       /* the stream's error count, this loss included */
  uint8_t node_errors;  /* the node's error count, this loss included */
  uint16_t reserved;    /* zero */
  const uint8_t *value; /* under last-value the stream's last payload; NULL
                           under status-only or when none was kept */
  size_t value_len;
} zext_stream_loss_t;

typedef void zext_stream_loss_fn(void *context,
                                   const zext_stream_loss_t *loss);

/* Where the two gates stand. */
#define ZEXT_STREAM_UNCLOCKED 0 /* no poll has had a clock */
#define ZEXT_STREAM_DELAYING 1  /* the start delay runs */
#define ZEXT_STREAM_INACTIVE 2  /* the condition does not hold */
#define ZEXT_STREAM_ACTIVE 3    /* every poll judges the streams */
#define ZEXT_STREAM_NO_SUPERVISOR 255

/* What a loss carries: the build's e2e-supervision-notify policy. */
#define ZEXT_STREAM_NOTIFY_STATUS_ONLY 0
#define ZEXT_STREAM_NOTIFY_LAST_VALUE 1

typedef struct zext_owned_stream_supervisor_t {
  void *_handle;
} zext_owned_stream_supervisor_t;
typedef struct zext_loaned_stream_supervisor_t {
  void *_handle;
} zext_loaned_stream_supervisor_t;
typedef struct zext_moved_stream_supervisor_t {
  zext_owned_stream_supervisor_t _this;
} zext_moved_stream_supervisor_t;

/* A supervisor of no stream yet over slot_count rows at slots and, under
 * last-value, slot_count cells of value_cell bytes at values (not read under
 * status-only, where it may be NULL). clock may be NULL. this_ holds the null
 * state on every error.
 *
 * Z_OK; Z_ERR_NULL for a NULL this_ or slots, or a NULL values under
 * last-value; Z_ERR_INVALID for a slot_count of 0 or past 2^32 - 1, a start
 * delay past 2147483647, or under last-value a value_cell of 0. */
#if defined(WZ_FEATURE_E2E_SUPERVISION) && WZ_FEATURE_E2E_SUPERVISION == 1
z_result_t zext_stream_supervisor_new(
    zext_owned_stream_supervisor_t *this_, zext_stream_slot_t *slots,
    size_t slot_count, uint8_t *values, size_t value_cell,
    uint32_t start_delay_ms, zext_stream_clock_fn *clock,
    void *clock_context);

/* Supervise a stream of period_ms that may miss factor periods, from sender,
 * and write its number to out_stream (which may be NULL). An awaited stream can
 * time out before its first reception. A stream of a sender marked absent is
 * absent with it.
 *
 * Z_OK; Z_ERR_NULL for a NULL or dropped supervisor; Z_ERR_INVALID for a
 * period or factor of 0, or a deadline past 2147483646 ms; Z_ERR_OVERFLOW when
 * the table is full. */
z_result_t zext_stream_supervisor_add(
    const zext_loaned_stream_supervisor_t *this_, uint32_t period_ms,
    uint16_t factor, uint32_t sender, bool awaited, uint32_t *out_stream);

/* The stream was received now, carrying payload (NULL with 0 for none), which
 * is kept under last-value. A loss it was in is over.
 *
 * Z_OK; Z_ERR_NULL for a NULL or dropped supervisor, or a NULL payload with a
 * length; Z_ERR_INVALID for a stream there is none of; Z_ERR_OVERFLOW under
 * last-value for a payload longer than the cell: the reception counts, the
 * value is not kept. */
z_result_t zext_stream_supervisor_received(
    const zext_loaned_stream_supervisor_t *this_, uint32_t stream,
    const uint8_t *payload, size_t len);

/* Whether the program's condition holds. Z_OK; Z_ERR_NULL for a NULL or
 * dropped supervisor. */
z_result_t zext_stream_supervisor_set_condition(
    const zext_loaned_stream_supervisor_t *this_, bool holds);

/* Mark a sender present or absent. The error counts are left as they are.
 * Z_OK, also when it already was; Z_ERR_NULL for a NULL or dropped supervisor;
 * Z_ERR_INVALID when no stream was added with that sender. */
z_result_t zext_stream_supervisor_set_sender_present(
    const zext_loaned_stream_supervisor_t *this_, uint32_t sender,
    bool present);

/* Set the callback, or clear it with NULL; a loss is counted either way. The
 * callback must be safe to call from the thread that polls, and context must
 * stay valid, for as long as it is set. Z_OK; Z_ERR_NULL for a NULL or dropped
 * supervisor. */
z_result_t zext_stream_supervisor_set_callback(
    const zext_loaned_stream_supervisor_t *this_, zext_stream_loss_fn *call,
    void *context);

/* Look at every stream now and tell the callback once for each newly lost;
 * out_told (which may be NULL) receives how many. Z_OK; Z_ERR_NULL for a NULL
 * or dropped supervisor. */
z_result_t zext_stream_supervisor_poll(
    const zext_loaned_stream_supervisor_t *this_, size_t *out_told);

/* The stream's error count. Z_OK; Z_ERR_NULL for a NULL or dropped supervisor
 * or a NULL out; Z_ERR_INVALID for a stream there is none of. */
z_result_t zext_stream_supervisor_stream_errors(
    const zext_loaned_stream_supervisor_t *this_, uint32_t stream,
    uint8_t *out);

/* The node's error count since the last activation; 0 for a NULL supervisor. */
uint8_t zext_stream_supervisor_node_errors(
    const zext_loaned_stream_supervisor_t *this_);

/* One of ZEXT_STREAM_UNCLOCKED, _DELAYING, _INACTIVE, _ACTIVE, or
 * ZEXT_STREAM_NO_SUPERVISOR. */
uint8_t zext_stream_supervisor_phase(
    const zext_loaned_stream_supervisor_t *this_);

/* ZEXT_STREAM_NOTIFY_STATUS_ONLY or _LAST_VALUE, or
 * ZEXT_STREAM_NO_SUPERVISOR. */
uint8_t zext_stream_supervisor_notify(
    const zext_loaned_stream_supervisor_t *this_);

/* The library polls every period_ms on a task of its own until stopped or
 * dropped; the callback then runs on that task. Z_OK; Z_ERR_NULL for a NULL or
 * dropped supervisor; Z_ERR_INVALID for a period of 0 or a task already
 * running; Z_ERR_GENERIC when the host gave no thread. Stopping waits for the
 * task, and is refused with Z_ERR_GENERIC from the task itself. Declared in the
 * multi-threaded arm only, as the tasks of the drop-in are. */
#if defined(Z_FEATURE_MULTI_THREAD) && Z_FEATURE_MULTI_THREAD == 1
z_result_t zext_stream_supervisor_start_task(
    const zext_loaned_stream_supervisor_t *this_, uint32_t period_ms);
z_result_t zext_stream_supervisor_stop_task(
    const zext_loaned_stream_supervisor_t *this_);
#endif

const zext_loaned_stream_supervisor_t *zext_stream_supervisor_loan(
    const zext_owned_stream_supervisor_t *this_);
zext_moved_stream_supervisor_t *zext_stream_supervisor_move(
    zext_owned_stream_supervisor_t *this_);
/* Stops the task first; the storage is the program's again once it returns.
 * Not from the callback or the clock. */
void zext_stream_supervisor_drop(zext_moved_stream_supervisor_t *this_);
void zext_internal_stream_supervisor_null(
    zext_owned_stream_supervisor_t *this_);
bool zext_internal_stream_supervisor_check(
    const zext_owned_stream_supervisor_t *this_);
#endif /* WZ_FEATURE_E2E_SUPERVISION */

/* End-to-end protection of the program's payload: a header in front of it
 * that lets a receiver judge whether the frame is the one its sender built
 * (a CRC, an identifier, a length) and whether it is the next one (a
 * counter). The header is described by a PROFILE the program hands over as
 * JSON text, with the rules a receiver judges by; the library holds no
 * deployment's layout or constants. Part of the unstable surface.
 *
 * THE SENDER (e2e-sender capability) protects a payload under the profile and
 * the program's header values, which are fixed when it is made: every field
 * but the CRC, the length and the counter, in the values text the profile
 * describes, and "@address" for the fields and parts the profile derives from
 * the node's address. It keeps a counter for each stream it sends on (the
 * instances of one message); a frame that is built carries the stream's next
 * value, a refused one consumes none. With crc_cache a stream keeps its last
 * frame, and protecting an unchanged payload again gives the same bytes
 * without the full CRC computation.
 *
 * THE RECEIVER (e2e-receiver capability) judges each frame it is handed in the
 * state it keeps per stream, in storage it allocates once when it is made, and
 * writes a verdict; the payload is reported whatever the verdict, and whether
 * a sample reaches the application is the program's choice. Its streams are
 * named by the program (one per message or instance), or, with the
 * e2e-sender-demux capability, kept one per sender, chosen by the sender
 * identity of the profile's message cell: slots taken in arrival order by
 * intact frames, or bound to a list of senders. A frame of a sender no slot
 * holds is judged in no stream and counted.
 *
 * OWNERSHIP AND THREADS. As for the segment sender: owned from *_new until
 * *_drop, which leaves the null state; the doors take the loan; a refusal
 * string is the program's to drop. One handle may be called from several
 * threads. */

typedef uint8_t zext_e2e_rollover_t;
#define ZEXT_E2E_ROLLOVER_REFUSE 0 /* refuse a stream's next frame */
#define ZEXT_E2E_ROLLOVER_WRAP 1   /* count on from zero */

typedef struct zext_owned_e2e_sender_t {
  void *_handle;
} zext_owned_e2e_sender_t;
typedef struct zext_loaned_e2e_sender_t {
  void *_handle;
} zext_loaned_e2e_sender_t;
typedef struct zext_moved_e2e_sender_t {
  zext_owned_e2e_sender_t _this;
} zext_moved_e2e_sender_t;

typedef struct zext_e2e_sender_options_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  uint64_t first_counter; /* the first frame of every stream carries it */
  size_t streams;         /* how many streams, at least 1 */
  zext_e2e_rollover_t rollover; /* ZEXT_E2E_ROLLOVER_* */
  bool crc_cache;         /* keep each stream's last frame */
} zext_e2e_sender_options_t;

/* One stream, a first counter of 0, refuse after the largest, no cache. */
#if defined(WZ_FEATURE_E2E_SENDER) && WZ_FEATURE_E2E_SENDER == 1
void zext_e2e_sender_options_default(zext_e2e_sender_options_t *this_);

/* A sender for profile_json with the fixed header values values_json, made as
 * options says (NULL: the defaults). this_ holds the null state on every
 * error; refusal may be NULL and, on _Z_ERR_CONFIG_INVALID_VALUE (-89), holds
 * the reason, beginning "profile" or "values" and naming the place.
 *
 * Z_OK; Z_ERR_NULL for a NULL this_, profile_json or values_json; Z_EINVAL
 * (-75) for text that is not UTF-8 or an unknown rollover;
 * _Z_ERR_CONFIG_INVALID_VALUE for a profile, values text or option refused (no
 * stream, a first counter the counter field cannot hold, values that state
 * the counter or leave a field out). */
z_result_t zext_e2e_sender_new(zext_owned_e2e_sender_t *this_,
                                 const char *profile_json,
                                 const char *values_json,
                                 const zext_e2e_sender_options_t *options,
                                 z_owned_string_t *refusal);

/* The size of the frame that protects payload_len bytes. Z_OK; Z_ERR_NULL. */
z_result_t zext_e2e_sender_frame_size(
    const zext_loaned_e2e_sender_t *this_, size_t payload_len, size_t *out);

/* Protect payload on stream: the frame written to out (room for capacity
 * bytes), its length to written, the counter it carries to counter (may be
 * NULL). Z_OK; Z_ERR_OVERFLOW (-74) when capacity is less than the frame;
 * Z_EINVAL (-75) when the frame is refused (no such stream, the stream sent its
 * largest value and does not wrap, a payload longer than the length field
 * describes), refusal saying why; Z_ERR_NULL for a NULL sender, out or
 * written, or a NULL payload with a length. Anything but Z_OK writes nothing
 * to out and consumes no counter value. The frame is written into out where
 * it lies, so out must not overlap payload. */
z_result_t zext_e2e_sender_protect(const zext_loaned_e2e_sender_t *this_,
                                     size_t stream, const uint8_t *payload,
                                     size_t len, uint8_t *out, size_t capacity,
                                     size_t *written, uint64_t *counter,
                                     z_owned_string_t *refusal);

/* The counter the stream's next frame carries; false when the stream is spent,
 * for no such stream, or a NULL argument. */
bool zext_e2e_sender_next(const zext_loaned_e2e_sender_t *this_,
                            size_t stream, uint64_t *out);

/* Make value the stream's next counter. Z_OK; Z_EINVAL for a value the counter
 * field cannot hold or no such stream; Z_ERR_NULL. */
z_result_t zext_e2e_sender_set(const zext_loaned_e2e_sender_t *this_,
                                 size_t stream, uint64_t value);

const zext_loaned_e2e_sender_t *zext_e2e_sender_loan(
    const zext_owned_e2e_sender_t *this_);
zext_moved_e2e_sender_t *zext_e2e_sender_move(
    zext_owned_e2e_sender_t *this_);
void zext_e2e_sender_drop(zext_moved_e2e_sender_t *this_);
void zext_internal_e2e_sender_null(zext_owned_e2e_sender_t *this_);
bool zext_internal_e2e_sender_check(const zext_owned_e2e_sender_t *this_);
#endif /* WZ_FEATURE_E2E_SENDER */

/* How a receiver's streams are chosen. */
#define ZEXT_E2E_KEYING_INDEXED 0         /* the program names the stream */
#define ZEXT_E2E_KEYING_SENDERS_ARRIVAL 1 /* a slot per sender, in arrival
                                               order (e2e-sender-demux) */
#define ZEXT_E2E_KEYING_SENDERS_BOUND 2   /* a slot per listed sender
                                               (e2e-sender-demux) */

/* What a verdict's status says. */
#define ZEXT_E2E_OK 0            /* intact, and the next frame */
#define ZEXT_E2E_FIRST 1         /* intact, and the stream's baseline */
#define ZEXT_E2E_REPEATED 2      /* intact, the same counter again */
#define ZEXT_E2E_OUT_OF_RANGE 3  /* intact, a step above the largest gap */
#define ZEXT_E2E_COUNTER_ERROR 4 /* either of the two, under a profile that
                                      reports them as one */
#define ZEXT_E2E_INTEGRITY 5     /* not intact: failed says which check */
#define ZEXT_E2E_UNSLOTTED 6     /* of a sender no slot holds */

/* The bits of failed. */
#define ZEXT_E2E_FAILED_CRC 1
#define ZEXT_E2E_FAILED_IDENT 2  /* the identifier is not the expected one */
#define ZEXT_E2E_FAILED_LENGTH 4 /* the length field disagrees with the
                                      frame */
#define ZEXT_E2E_FAILED_SHORT 8  /* shorter than the header */

/* The values of unslotted. */
#define ZEXT_E2E_SLOTTED 0
#define ZEXT_E2E_NOT_LISTED 1 /* the bound list does not name the sender */
#define ZEXT_E2E_SLOTS_FULL 2 /* every slot is another sender's */

/* The bits of has: which numbers of a verdict hold a value (0 otherwise). */
#define ZEXT_E2E_HAS_COUNTER 1
#define ZEXT_E2E_HAS_STEP 2
#define ZEXT_E2E_HAS_KIND 4
#define ZEXT_E2E_HAS_RESULT 8
#define ZEXT_E2E_HAS_SENDER 16
#define ZEXT_E2E_HAS_STREAM 32
#define ZEXT_E2E_HAS_SILENCE 64

typedef struct zext_owned_e2e_receiver_t {
  void *_handle;
} zext_owned_e2e_receiver_t;
typedef struct zext_loaned_e2e_receiver_t {
  void *_handle;
} zext_loaned_e2e_receiver_t;
typedef struct zext_moved_e2e_receiver_t {
  zext_owned_e2e_receiver_t _this;
} zext_moved_e2e_receiver_t;

typedef struct zext_e2e_receiver_options_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  uint64_t max_gap;       /* the largest gap, at most the profile's ceiling;
                             0 for the profile's own */
  const uint64_t *senders; /* the bound list, BORROWED for the call */
  size_t senders_len;
  size_t streams;         /* streams, or sender slots, at least 1 */
  uint8_t keying;         /* ZEXT_E2E_KEYING_* */
} zext_e2e_receiver_options_t;

/* One stream named by the program, the profile's gap. */
#if defined(WZ_FEATURE_E2E_RECEIVER) && WZ_FEATURE_E2E_RECEIVER == 1
void zext_e2e_receiver_options_default(zext_e2e_receiver_options_t *this_);
#endif

/* The verdict on one frame. The payload is frame + payload_offset, for
 * payload_len bytes, whatever the status. */
typedef struct zext_e2e_verdict_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  uint8_t status;    /* ZEXT_E2E_OK ... _UNSLOTTED */
  uint8_t failed;    /* ZEXT_E2E_FAILED_* bits */
  uint8_t has;       /* ZEXT_E2E_HAS_* bits */
  uint8_t timeout;   /* 1 when the silence before it exceeded the profile's
                        timeout; never when the profile's timeout_ms is 0,
                        which states no timeout */
  uint8_t unslotted; /* ZEXT_E2E_SLOTTED, _NOT_LISTED or _SLOTS_FULL */
  uint8_t reserved[3];
  uint64_t counter;
  uint64_t step;     /* from the stream's baseline */
  uint64_t kind;     /* the message cell's parts */
  uint64_t result;
  uint64_t sender;
  uint64_t silence_ms;
  size_t stream;     /* the stream or slot it was judged in */
  size_t payload_offset;
  size_t payload_len;
} zext_e2e_verdict_t;

/* A receiver of profile_json's frames, made as options says (NULL: the
 * defaults). expected_json gives the identifier the profile's judge.ident
 * names, in the shape of a sender's values text (other fields it states are
 * not read); it may be NULL when the profile judges no identifier. this_ holds
 * the null state on every error; refusal may be NULL.
 *
 * Z_OK; Z_ERR_NULL for a NULL this_ or profile_json; Z_EINVAL (-75) for text
 * that is not UTF-8, an unknown keying, or a NULL senders with a length;
 * ZEXT_ERR_UNSUPPORTED for sender keying in a build without
 * e2e-sender-demux; _Z_ERR_CONFIG_INVALID_VALUE (-89) for a profile, expected
 * text or option refused (no stream, a gap above the profile's ceiling, sender
 * keying under a cell with no sender, more slots than E2E_SENDER_SLOTS, a bound
 * list that does not fit), refusal saying why. */
#if defined(WZ_FEATURE_E2E_RECEIVER) && WZ_FEATURE_E2E_RECEIVER == 1
z_result_t zext_e2e_receiver_new(zext_owned_e2e_receiver_t *this_,
                                   const char *profile_json,
                                   const char *expected_json,
                                   const zext_e2e_receiver_options_t *options,
                                   z_owned_string_t *refusal);

/* Judge frame, received at now_ms (the program's clock) on stream; under
 * sender keying stream is 0 and the receiver chooses. Z_OK with the verdict;
 * Z_EINVAL for no such stream (out zeroed, nothing moved); Z_ERR_NULL for a
 * NULL receiver or out, or a NULL frame with a length. */
z_result_t zext_e2e_receiver_judge(const zext_loaned_e2e_receiver_t *this_,
                                     size_t stream, const uint8_t *frame,
                                     size_t len, uint64_t now_ms,
                                     zext_e2e_verdict_t *out);

/* With e2e-sender-demux: how many frames were judged in no slot, by reason
 * (either out may be NULL), and the sender a slot holds (false for a free
 * slot or no such slot). */
#if defined(WZ_FEATURE_E2E_SENDER_DEMUX) && WZ_FEATURE_E2E_SENDER_DEMUX == 1
z_result_t zext_e2e_receiver_counts(
    const zext_loaned_e2e_receiver_t *this_, uint64_t *not_listed,
    uint64_t *full);
bool zext_e2e_receiver_slot_sender(const zext_loaned_e2e_receiver_t *this_,
                                     size_t slot, uint64_t *out);
#endif

const zext_loaned_e2e_receiver_t *zext_e2e_receiver_loan(
    const zext_owned_e2e_receiver_t *this_);
zext_moved_e2e_receiver_t *zext_e2e_receiver_move(
    zext_owned_e2e_receiver_t *this_);
void zext_e2e_receiver_drop(zext_moved_e2e_receiver_t *this_);
void zext_internal_e2e_receiver_null(zext_owned_e2e_receiver_t *this_);
bool zext_internal_e2e_receiver_check(
    const zext_owned_e2e_receiver_t *this_);
#endif /* WZ_FEATURE_E2E_RECEIVER */

/* ---- Instance keys (instance-key) --------------------------------------- */

/* Which instance of a message a sample is, read from fields of its payload.
 * A message is published on one key expression whatever its instance; a
 * KEYER names up to the build's INSTANCE_KEY_FIELDS fields of the payload's
 * protobuf message (integers, enumerations by their numbers, or strings), read
 * through the program's schema, and the values each may take. The
 * instance of a sample is the position of its values in the product of those
 * lists, row-major (the last field varies fastest), at most
 * INSTANCES_PER_MESSAGE of them; it is never on the wire. A node makes one
 * keyer per message and direction, with the values it sends or receives.
 *
 * A sample of no instance is DROPPED and counted: its payload is not a message
 * of the schema, a key field that has presence is absent (a field without
 * presence reads as 0 or the empty string), or a value is in no list. Drops are
 * reported at the rate the description states: the first after a quiet
 * interval carries the count since the last report, and with the event-ring
 * capability each report is also an event of ZEXT_EVENT_SOURCE_
 * INSTANCE_KEY_DROPPED.
 *
 * The instance is the STREAM of the end-to-end doors: with e2e-receiver,
 * zext_instance_keyer_judge judges a frame in the receiver's stream of the
 * instance its payload is; with e2e-sender, zext_instance_keyer_protect
 * protects a payload on the sender's counter stream of its instance. A receiver
 * that keeps its streams per sender (e2e-sender-demux) is refused: instance
 * keys and sender slots are exclusive on one message. The last value of each
 * instance is kept in storage the program gives.
 *
 * THE SCHEMA is the FileDescriptorSet protoc compiles the program's .proto
 * files into when the program is built (protoc --include_imports -o), handed
 * over as bytes. A build with the proto-text capability (WZ_FEATURE_PROTO_TEXT
 * of the config.h of the library's build) also reads the files' text itself,
 * through zext_proto_file_t; a build without it links no text reader, and
 * those declarations are not made.
 *
 * OWNERSHIP AND THREADS. As for the end-to-end doors. The judging and
 * protecting doors hold the keyer's lock, then the receiver's or the
 * sender's. Part of the unstable surface. */

#if defined(WZ_FEATURE_PROTO_TEXT) && WZ_FEATURE_PROTO_TEXT == 1
/* One .proto file: the name other files import it by, and its text, both
 * NUL-terminated UTF-8, borrowed for the call. Its size is fixed with this
 * header, as an array of files the program allocates is strided by it: a
 * file that needs more is a new type. */
typedef struct zext_proto_file_t {
  const char *name;
  const char *text;
} zext_proto_file_t;
#endif

typedef struct zext_owned_instance_keyer_t {
  void *_handle;
} zext_owned_instance_keyer_t;
typedef struct zext_loaned_instance_keyer_t {
  void *_handle;
} zext_loaned_instance_keyer_t;
typedef struct zext_moved_instance_keyer_t {
  zext_owned_instance_keyer_t _this;
} zext_moved_instance_keyer_t;

typedef struct zext_instance_keyer_options_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  uint8_t *storage;      /* the last values, value_capacity bytes per
                            instance; the program's, valid and untouched until
                            the keyer is dropped */
  size_t storage_len;
  size_t value_capacity; /* 0 keeps no last values */
} zext_instance_keyer_options_t;

/* What became of one sample. */
#define ZEXT_INSTANCE_KEY_INDEXED 0     /* instance is its index */
#define ZEXT_INSTANCE_KEY_UNDECODABLE 1 /* not a message of the schema, or a
                                             frame shorter than its header */
#define ZEXT_INSTANCE_KEY_ABSENT 2      /* field names the absent key field */
#define ZEXT_INSTANCE_KEY_NOT_LISTED 3  /* field names the key field whose
                                             value is in no list */

/* What became of the instance's last value. */
#define ZEXT_INSTANCE_KEY_LAST_NOT_KEPT 0   /* none kept, or dropped */
#define ZEXT_INSTANCE_KEY_LAST_RECORDED 1   /* the payload is now its last */
#define ZEXT_INSTANCE_KEY_LAST_NOT_INTACT 2 /* the frame is not intact */
#define ZEXT_INSTANCE_KEY_LAST_TOO_LONG 3   /* longer than an instance's room */

typedef struct zext_instance_key_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  uint8_t status;   /* ZEXT_INSTANCE_KEY_* */
  uint8_t reported; /* 1 when this drop carries the report of the drops since
                       the last one */
  uint8_t last;     /* ZEXT_INSTANCE_KEY_LAST_* */
  uint8_t reserved;
  uint32_t field;   /* for _ABSENT and _NOT_LISTED, in the description's order */
  uint64_t dropped; /* when reported, the drops since the last report */
  size_t instance;  /* for _INDEXED */
} zext_instance_key_t;

#if defined(WZ_FEATURE_INSTANCE_KEY) && WZ_FEATURE_INSTANCE_KEY == 1
void zext_instance_keyer_options_default(
    zext_instance_keyer_options_t *this_);

/* A keyer of the message description names, over the schema in the len
 * bytes at bytes, a FileDescriptorSet. description is JSON:
 *   {"message": "<full name, package included>",
 *    "fields": [{"path": "<field>" or "<holder>.<field>",
 *                "values": [<integer>, {"range": [<low>, <high>]}, ...]
 *                          or ["<string>", ...]}, ...],
 *    "report_interval_ms": <n>}
 * options may be NULL (no last values). On _Z_ERR_CONFIG_INVALID_VALUE (-89),
 * for a schema, a description or storage that is refused, refusal (which may
 * be NULL) holds the reason, beginning schema, description or storage, or
 * naming the limit exceeded. Z_ERR_NULL (-127) for a NULL argument the call
 * needs, NULL bytes with a length, or NULL storage with a value_capacity;
 * Z_EINVAL (-75) for a description that is not UTF-8. */
z_result_t zext_instance_keyer_from_descriptor_set(
    zext_owned_instance_keyer_t *this_, const uint8_t *bytes, size_t len,
    const char *description, const zext_instance_keyer_options_t *options,
    z_owned_string_t *refusal);
#if defined(WZ_FEATURE_PROTO_TEXT) && WZ_FEATURE_PROTO_TEXT == 1
/* The same keyer over the file_count .proto files (every one is read, with
 * what it imports), in a build with proto-text. Z_ERR_NULL also for NULL files
 * with a count or a file with a NULL name or text; Z_EINVAL for any text that
 * is not UTF-8. */
z_result_t zext_instance_keyer_new(
    zext_owned_instance_keyer_t *this_, const zext_proto_file_t *files,
    size_t file_count, const char *description,
    const zext_instance_keyer_options_t *options,
    z_owned_string_t *refusal);
#endif
z_result_t zext_instance_keyer_instances(
    const zext_loaned_instance_keyer_t *this_, size_t *out);
/* The instance payload, received or about to be sent at now_ms, is; an
 * indexed payload becomes the instance's last value. Z_OK whatever out says. */
z_result_t zext_instance_keyer_index(
    const zext_loaned_instance_keyer_t *this_, const uint8_t *payload,
    size_t len, uint64_t now_ms, zext_instance_key_t *out);
/* The report of the drops held since the last one, when the interval has
 * passed: true, out naming the latest drop's reason and the count. */
bool zext_instance_keyer_flush(const zext_loaned_instance_keyer_t *this_,
                                 uint64_t now_ms, zext_instance_key_t *out);
z_result_t zext_instance_keyer_counts(
    const zext_loaned_instance_keyer_t *this_, uint64_t *undecodable,
    uint64_t *absent, uint64_t *not_listed);
/* Copy an instance's last value: Z_OK; Z_CHANNEL_NODATA (2) before its first;
 * Z_ERR_OVERFLOW (-74) when capacity is short (len is the value's length);
 * Z_EINVAL for an instance the keyer has not or a keyer without storage. */
z_result_t zext_instance_keyer_last(
    const zext_loaned_instance_keyer_t *this_, size_t instance, uint8_t *out,
    size_t capacity, size_t *len);
/* Make value an instance's last value (what a publisher sends before its
 * first, say). Z_ERR_OVERFLOW for a value longer than an instance's room. */
z_result_t zext_instance_keyer_set_last(
    const zext_loaned_instance_keyer_t *this_, size_t instance,
    const uint8_t *value, size_t len);
/* With e2e-receiver: judge frame in receiver's stream of the instance its
 * payload (what follows the receiver's header) is. Z_OK whatever key and
 * verdict say; verdict is zeroed for a dropped frame, which moves nothing.
 * _Z_ERR_CONFIG_INVALID_VALUE for a receiver kept per sender or with fewer
 * streams than the keyer has instances. */
#if defined(WZ_FEATURE_E2E_RECEIVER) && WZ_FEATURE_E2E_RECEIVER == 1
z_result_t zext_instance_keyer_judge(
    const zext_loaned_instance_keyer_t *this_,
    const zext_loaned_e2e_receiver_t *receiver, const uint8_t *frame,
    size_t len, uint64_t now_ms, zext_instance_key_t *key,
    zext_e2e_verdict_t *verdict);
#endif
/* With e2e-sender: protect payload on sender's counter stream of its
 * instance. Z_EINVAL when the payload is no instance (key says why; nothing is
 * built and no counter value consumed); Z_ERR_OVERFLOW when capacity is
 * short; _Z_ERR_CONFIG_INVALID_VALUE for a sender with fewer streams than the
 * keyer has instances. */
#if defined(WZ_FEATURE_E2E_SENDER) && WZ_FEATURE_E2E_SENDER == 1
z_result_t zext_instance_keyer_protect(
    const zext_loaned_instance_keyer_t *this_,
    const zext_loaned_e2e_sender_t *sender, const uint8_t *payload,
    size_t len, uint64_t now_ms, uint8_t *out, size_t capacity,
    size_t *written, uint64_t *counter, zext_instance_key_t *key);
#endif
const zext_loaned_instance_keyer_t *zext_instance_keyer_loan(
    const zext_owned_instance_keyer_t *this_);
zext_moved_instance_keyer_t *zext_instance_keyer_move(
    zext_owned_instance_keyer_t *this_);
/* The storage of the last values is the program's again once it returns. */
void zext_instance_keyer_drop(zext_moved_instance_keyer_t *this_);
void zext_internal_instance_keyer_null(zext_owned_instance_keyer_t *this_);
bool zext_internal_instance_keyer_check(
    const zext_owned_instance_keyer_t *this_);
#endif /* WZ_FEATURE_INSTANCE_KEY */

/* This library's own result codes of the doors below, outside zenoh-pico's
 * own codes (-128 to -65), so a later zenoh-pico code cannot take them. */
#define ZEXT_ERR_POLICY_OFF (-2)  /* the build's policy does not allow what
                                       the call states; nothing was sent */
#define ZEXT_ERR_UNSUPPORTED (-3) /* the session's engine, or this build, does
                                       not do what the call asks; nothing was
                                       declared or sent */
/* A declaration refused by a closed key set (key-set = closed): the key is
 * not one of the image's set (zext_config_key_set), or the image declares no
 * entity of this kind on it. Nothing was declared or told. */
#define ZEXT_ERR_KEY_OUTSIDE_SET (-31)
#define ZEXT_ERR_KEY_ROLE_UNDECLARED (-32)
#define ZEXT_ERR_SCOUT_REENTERED (-25) /* z_scout, or a z_open that scouts,
                                            asked from inside a scout's callback
                                            on the cooperative engine: refused
                                            at once, nothing was sent */
#define ZEXT_ERR_NO_OWNED_ADDRESS (-30) /* z_open: the zid is to be derived
                                             from the node's own address and
                                             the config states no
                                             zext/owned-address, no listener
                                             and no zid; nothing was dialled */

/* The declaration watch: what the peers of a session declare and retract,
 * told to the program. Present only in a build with the
 * remote-declaration-watch or the declarations-synced-event capability.
 *
 * A watch is of one kind of entity, and is told each one a peer declares
 * (ZEXT_DECL_DECLARED, with the id the peer declared it under and its key)
 * and each one it retracts (ZEXT_DECL_UNDECLARED, with the id and, for a
 * subscriber or a queryable, the key it was declared on, which the peer's
 * table names: the wire names none, so a token's retraction has no key).
 * Declared with options (zext_decl_watch_declare_with_options), a watch may
 * be narrowed to a key expression: it is told the declarations on a key that
 * intersects it and the retraction of each, judged by the key it was declared
 * on. With remote-declaration-watch every event names the peer, as
 * the zenoh id its link's handshake gave; without it zid_len is 0. With
 * declarations-synced-event a watch is told once for each establishment of a
 * link that the peer has sent everything it held when the link came up
 * (ZEXT_DECL_SYNCED); without it that event is never told.
 *
 * A watch of subscribers or queryables is told first what each peer holds
 * when it is declared, as ZEXT_DECL_DECLARED events ahead of every live
 * event of that link, then what the peers declare and retract from then on,
 * on every link the session holds and every link that comes up later. Each
 * declaration is told once, or, when the library had no room to hold the
 * events a watch is owed, the watch is told how many it lost (ZEXT_DECL_LOST,
 * the count in id) ahead of its next event. A watch of tokens hears only what comes after it
 * is declared. A watch declared after a link's peer finished its initial
 * declarations is not told ZEXT_DECL_SYNCED for that link. A link that is
 * lost tells no undeclaration for what its peer held, and the members of a
 * multicast group are not watched. */

/* What an event says. */
#define ZEXT_DECL_DECLARED 0
#define ZEXT_DECL_UNDECLARED 1
#define ZEXT_DECL_SYNCED 2
#define ZEXT_DECL_LOST 3 /* added in minor version 3 */

/* The kind of entity a watch is of. */
#define ZEXT_DECL_SUBSCRIBER 0
#define ZEXT_DECL_QUERYABLE 1
#define ZEXT_DECL_TOKEN 2

/* When an event's declaration was made, against the watch. */
#define ZEXT_DECL_PHASE_UNSTATED 0 /* a _LOST, which may span both */
#define ZEXT_DECL_PHASE_INITIAL 1  /* the peer held it when the watch was
                                      declared: told in the watch's catch-up,
                                      ahead of every live event */
#define ZEXT_DECL_PHASE_LIVE 2     /* made after, and every _UNDECLARED and
                                      _SYNCED */

/* One event, as the callback reads it: 64 bytes on a 64-bit target, 48 on a
 * 32-bit one. It and the key it points to are valid only for the call. */
typedef struct zext_decl_event_t {
  size_t struct_size; /* the bytes the library filled (below) */
  uint8_t kind;      /* ZEXT_DECL_DECLARED, _UNDECLARED, _SYNCED or _LOST */
  uint8_t entity;    /* the kind the watch is of: ZEXT_DECL_SUBSCRIBER,
                        _QUERYABLE or _TOKEN */
  uint8_t zid_len;   /* how many bytes of zid name the peer; 0 when the peer
                        is not known */
  uint8_t reserved;  /* zero */
  uint64_t id;       /* the id the peer declared the entity under, which its
                        undeclaration names again; 0 for _SYNCED; the
                        count of events lost for _LOST */
  const char *keyexpr; /* the key of a _DECLARED, and of the declaration an
                          _UNDECLARED retracts where the library knows it
                          (a subscriber's or a queryable's); not
                          NUL-terminated; NULL for the others */
  size_t keyexpr_len;
  uint8_t zid[16];   /* the peer's zenoh id in the layout of z_id_t, zero past
                        zid_len */
  uint8_t phase;     /* a ZEXT_DECL_PHASE_* value; read it only when it ends at
                        or under struct_size */
  uint8_t reserved_tail[7]; /* zero */
} zext_decl_event_t;

/* THE STRUCTS A CALLBACK IS HANDED (this one, zext_stream_loss_t and
 * zext_replay_sample_t) are the library's, valid for the call. Each starts
 * with size_t struct_size, the bytes the library filled, and a member is
 * only ever added at its end: a program reads a member only when the member
 * ends at or under struct_size, so a program built against a later header
 * reads none this library does not fill.
 *
 * The program's callback. It runs where the session hands out its callbacks,
 * with no lock of the library held, so it may call into the session. */
typedef void zext_decl_watch_fn(void *context,
                                  const zext_decl_event_t *event);

/* Runs once, after the last call, when the watch lets go of context. */
typedef void zext_decl_watch_drop_fn(void *context);

/* An owned watch; NULL in _val when it holds none. */
typedef struct zext_owned_decl_watch_t {
  void *_val;
} zext_owned_decl_watch_t;

/* Watch the peers of session for the entity kind named (ZEXT_DECL_SUBSCRIBER,
 * _QUERYABLE or _TOKEN), telling each event to call with context, and write
 * the watch to watch. drop may be NULL.
 *
 * The library takes context on every path: on a refusal drop(context) runs
 * before this returns and watch is left NULL. Otherwise drop(context) runs once
 * the watch is dropped, or when the session is closed if that comes first.
 *
 * Z_OK; Z_ERR_NULL for a NULL watch, call or session; Z_ERR_INVALID for
 * another entity kind; Z_ERR_SESSION_CLOSED for a closed session;
 * ZEXT_ERR_UNSUPPORTED when the session's engine does not watch, or the
 * build hears no declaration of that kind; _Z_ERR_SYSTEM_OUT_OF_MEMORY when
 * the session holds as many watches as its MAX_DECL_WATCHES admits, or as
 * many observers of what a peer declares as their bound allows. */
#if (defined(WZ_FEATURE_REMOTE_DECLARATION_WATCH) && \
    WZ_FEATURE_REMOTE_DECLARATION_WATCH == 1) || \
    (defined(WZ_FEATURE_DECLARATIONS_SYNCED_EVENT) && \
    WZ_FEATURE_DECLARATIONS_SYNCED_EVENT == 1)
z_result_t zext_decl_watch_declare(const z_loaned_session_t *session,
                                     zext_owned_decl_watch_t *watch,
                                     uint8_t entity,
                                     zext_decl_watch_fn *call,
                                     zext_decl_watch_drop_fn *drop,
                                     void *context);

/* Stop the watch and leave it NULL: no event is told after this returns, and
 * drop(context) has run by then, unless this is called from inside the
 * watch's own callback, when it runs as the callback returns. A NULL watch, or
 * one that holds none, is left as it is. */
void zext_decl_watch_drop(zext_owned_decl_watch_t *watch);
#endif

/* How a watch is declared. struct_size is the program's sizeof of the struct,
 * which zext_decl_watch_options_default keeps; a member is only ever added at
 * the end. */
typedef struct zext_decl_watch_options_t {
  size_t struct_size;
  const z_loaned_keyexpr_t *keyexpr; /* the key a declaration must intersect
                                        to be told, borrowed for the call;
                                        NULL for every key */
} zext_decl_watch_options_t;

/* Fill in the default options: every key. */
#if (defined(WZ_FEATURE_REMOTE_DECLARATION_WATCH) && \
    WZ_FEATURE_REMOTE_DECLARATION_WATCH == 1) || \
    (defined(WZ_FEATURE_DECLARATIONS_SYNCED_EVENT) && \
    WZ_FEATURE_DECLARATIONS_SYNCED_EVENT == 1)
void zext_decl_watch_options_default(zext_decl_watch_options_t *options);

/* zext_decl_watch_declare, declared as options say (NULL: the defaults).
 * Refused as zext_decl_watch_declare is, and besides: Z_ERR_INVALID for a key
 * that is not UTF-8; Z_EINVAL for options whose struct_size is under the
 * struct's first version, ZEXT_ERR_UNSUPPORTED for options longer than this
 * build's with a byte set past it; ZEXT_ERR_UNSUPPORTED for a keyed watch of
 * tokens, whose retractions name no key the library could judge them by;
 * _Z_ERR_SYSTEM_OUT_OF_MEMORY for a key longer than any the session holds. */
z_result_t zext_decl_watch_declare_with_options(
    const z_loaned_session_t *session, zext_owned_decl_watch_t *watch,
    uint8_t entity, const zext_decl_watch_options_t *options,
    zext_decl_watch_fn *call, zext_decl_watch_drop_fn *drop, void *context);
#endif

/* z_get, addressed to the one node peer names: it is asked on the link that
 * reaches that node and on no other, not of the session's own queryables and
 * not of a multicast group. A node the session has no link to is not asked,
 * and the get completes with no reply; it is never widened to the others.
 * Present in every build with the query plane; the build's targeted-query
 * policy decides whether it is allowed.
 *
 * callback and the moved parts of options are consumed on every path, as
 * z_get consumes them; on a refusal the callback's drop runs before this
 * returns. ZEXT_ERR_POLICY_OFF when the targeted-query policy is off;
 * Z_ERR_INVALID for an all-zero peer; Z_ERR_NULL for a NULL peer;
 * ZEXT_ERR_UNSUPPORTED when the session's engine cannot address a get to
 * one node; each sends nothing. Otherwise what z_get answers.
 *
 * Declared where the drop-in header declares z_get: its types are the query
 * plane's, which a header without Z_FEATURE_QUERY does not have. */
#if defined(Z_FEATURE_QUERY) && Z_FEATURE_QUERY == 1 && \
    defined(WZ_FEATURE_GET_TO_PEER) && WZ_FEATURE_GET_TO_PEER == 1
z_result_t zext_get_to_peer(const z_loaned_session_t *session,
                              const z_loaned_keyexpr_t *keyexpr,
                              const char *parameters,
                              z_moved_closure_reply_t *callback,
                              z_get_options_t *options, const z_id_t *peer);
#endif

/* A get told how it ended. zenoh-pico ends a get with the drop of its reply
 * closure and says no more; these doors call ended once, with the closure's
 * context, before the closure's drop, on every path the closure is consumed
 * on, a refusal included. The end is the get's, whatever its replies were: a
 * get some peers answered and whose deadline passed first is _TIMED_OUT. A
 * get that reached nobody is _ANSWERED; one the call answers an error for is
 * _REFUSED, or _CANCELLED for a token cancelled before the call. A NULL
 * callback is told nothing.
 *
 * Options are sized (see SIZED STRUCTS); zext_get_options_default writes
 * none of the members set. destination, when not NULL, asks the get of that
 * node alone, admitted as zext_get_to_peer admits its peer; fallback is
 * reserved and only 0 is taken; reserved is zero. With NULL ext each door is
 * its upstream twin. ZEXT_ERR_UNSUPPORTED for a fallback or a reserved byte
 * set, for a destination of a liveliness get, and from an engine that keeps
 * no end of a get (the tokio engine), each with nothing asked. Present only
 * in a build with the get-options capability. */
#if defined(Z_FEATURE_QUERY) && Z_FEATURE_QUERY == 1 && \
    defined(WZ_FEATURE_GET_OPTIONS) && WZ_FEATURE_GET_OPTIONS == 1
#define ZEXT_GET_ANSWERED 0
#define ZEXT_GET_TIMED_OUT 1
#define ZEXT_GET_CANCELLED 2
#define ZEXT_GET_CLOSED 3
#define ZEXT_GET_REFUSED 4

typedef void zext_get_end_fn(void *context, uint8_t end);

typedef struct zext_get_options_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  zext_get_end_fn *ended;
  const z_id_t *destination;
  uint8_t fallback;
  uint8_t reserved[7];
} zext_get_options_t;

void zext_get_options_default(zext_get_options_t *options);
z_result_t zext_get(const z_loaned_session_t *session,
                    const z_loaned_keyexpr_t *keyexpr, const char *parameters,
                    z_moved_closure_reply_t *callback, z_get_options_t *options,
                    const zext_get_options_t *ext);
#if defined(Z_FEATURE_LIVELINESS) && Z_FEATURE_LIVELINESS == 1
z_result_t zext_liveliness_get(const z_loaned_session_t *session,
                               const z_loaned_keyexpr_t *keyexpr,
                               z_moved_closure_reply_t *callback,
                               z_liveliness_get_options_t *options,
                               const zext_get_options_t *ext);
#endif
#endif

/* ---- The links an entity may use (switch-doors) ------------------------- */

/* A set of the session's links, one bit per slot: bit n names slot n. The
 * engine numbers the links: the link the session dialled is slot 0, the port
 * in row n of the list the session listens on is slot n + 1 (the links that
 * port takes share it), and the multicast group in row k of the list of
 * groups the session joins is slot 32 + k. A link no slot names (a port past
 * row 30, a group past row 31) is used by an entity that states no set only.
 * Part of the unstable surface, and present only in a build with the
 * switch-doors, the token-state or the matching-links capability. The 64
 * slots are fixed: a set of more links is a new type with doors of its own,
 * as a stream's slot rows are, and this one keeps its size and meaning. */
typedef struct {
  uint64_t slots;
} zext_link_set_t;

/* Write into out the set of the count slots slots names; a slot named twice
 * is named once. Z_OK; Z_ERR_NULL for a NULL out, or a NULL slots with a
 * count; Z_ERR_INVALID for no slot or a slot past 63. A refused call leaves
 * out as it was. */
#if defined(WZ_FEATURE_SWITCH_DOORS) && WZ_FEATURE_SWITCH_DOORS == 1
z_result_t zext_link_set_from_slots(const uint8_t *slots, size_t count,
                                      zext_link_set_t *out);
#endif

/* The upstream calls, each limited to the links of the set links names: an
 * entity is declared to the nodes behind those links only and hears and
 * answers nothing that arrives over the others; a querier's gets, a get and a
 * put go out on those links only. A NULL links states no set, and the call is
 * its upstream twin's. The session's entity-link-restriction policy, as its
 * open resolved it, decides whether a set is allowed.
 *
 * What the call moves in (a closure, a payload, the options' moved values) is
 * consumed on every path, as the upstream call consumes it, and a refused
 * declaration leaves its owned object NULL; each refusal declares and sends
 * nothing. Z_ERR_INVALID for a set that names no slot; Z_ERR_NULL for a NULL
 * session; ZEXT_ERR_POLICY_OFF while entity-link-restriction is off;
 * ZEXT_ERR_UNSUPPORTED when the session's engine cannot limit a call to some
 * of its links. Otherwise what the upstream call answers. A publisher's set is
 * kept by the session with the publisher, and every put and delete of it that
 * states no set of its own goes by it. */
#if defined(WZ_FEATURE_SWITCH_DOORS) && WZ_FEATURE_SWITCH_DOORS == 1 && \
    defined(Z_FEATURE_QUERY) && Z_FEATURE_QUERY == 1 && \
    defined(Z_FEATURE_QUERYABLE) && Z_FEATURE_QUERYABLE == 1 && \
    defined(Z_FEATURE_LIVELINESS) && Z_FEATURE_LIVELINESS == 1
z_result_t zext_declare_publisher_on_links(
    const z_loaned_session_t *session, z_owned_publisher_t *publisher,
    const z_loaned_keyexpr_t *keyexpr, const z_publisher_options_t *options,
    const zext_link_set_t *links);
z_result_t zext_declare_subscriber_on_links(
    const z_loaned_session_t *session, z_owned_subscriber_t *subscriber,
    const z_loaned_keyexpr_t *keyexpr, z_moved_closure_sample_t *callback,
    const z_subscriber_options_t *options, const zext_link_set_t *links);
z_result_t zext_declare_queryable_on_links(
    const z_loaned_session_t *session, z_owned_queryable_t *queryable,
    const z_loaned_keyexpr_t *keyexpr, z_moved_closure_query_t *callback,
    const z_queryable_options_t *options, const zext_link_set_t *links);
z_result_t zext_liveliness_declare_token_on_links(
    const z_loaned_session_t *session, z_owned_liveliness_token_t *token,
    const z_loaned_keyexpr_t *keyexpr,
    const z_liveliness_token_options_t *options,
    const zext_link_set_t *links);
z_result_t zext_liveliness_declare_subscriber_on_links(
    const z_loaned_session_t *session, z_owned_subscriber_t *subscriber,
    const z_loaned_keyexpr_t *keyexpr, z_moved_closure_sample_t *callback,
    z_liveliness_subscriber_options_t *options, const zext_link_set_t *links);
z_result_t zext_declare_querier_on_links(const z_loaned_session_t *session,
                                           z_owned_querier_t *querier,
                                           const z_loaned_keyexpr_t *keyexpr,
                                           z_querier_options_t *options,
                                           const zext_link_set_t *links);
z_result_t zext_get_on_links(const z_loaned_session_t *session,
                               const z_loaned_keyexpr_t *keyexpr,
                               const char *parameters,
                               z_moved_closure_reply_t *callback,
                               z_get_options_t *options,
                               const zext_link_set_t *links);
z_result_t zext_put_on_links(const z_loaned_session_t *session,
                               const z_loaned_keyexpr_t *keyexpr,
                               z_moved_bytes_t *payload,
                               const z_put_options_t *options,
                               const zext_link_set_t *links);
#endif

/* ---- A key declared on a set of links (keyexpr-on-links) ---------------- */

#if defined(WZ_FEATURE_KEYEXPR_ON_LINKS) && WZ_FEATURE_KEYEXPR_ON_LINKS == 1
/* z_declare_keyexpr, the declaration told to the nodes behind the links of the
 * set only: a declaration apart from one of the same key on other links or on
 * none, shared by a later declaration of the key on the same set alone. An
 * entity declared on the key names it by the declaration only where the
 * entity's own set lies within this one; a put or a get, which may go to any
 * link, names the key whole. declared is written on Z_OK alone. The refusals
 * are the ones above. */
z_result_t zext_declare_keyexpr_on_links(const z_loaned_session_t *session,
                                           z_owned_keyexpr_t *declared,
                                           const z_loaned_keyexpr_t *keyexpr,
                                           const zext_link_set_t *links);
#endif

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
 * the struct's size rule, and Z_ERR_INVALID for a member zero or past its
 * range; Z_ERR_NULL for a NULL session; ZEXT_ERR_POLICY_OFF while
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
z_result_t zext_put_with_retry(const z_loaned_session_t *session,
                               const z_loaned_keyexpr_t *keyexpr,
                               z_moved_bytes_t *payload,
                               const z_put_options_t *options,
                               const zext_admission_retry_t *retry);
z_result_t zext_delete_with_retry(const z_loaned_session_t *session,
                                  const z_loaned_keyexpr_t *keyexpr,
                                  const z_delete_options_t *options,
                                  const zext_admission_retry_t *retry);

/* The upstream z_publisher_put and z_publisher_delete, made with the retry
 * retry states, as zext_put_with_retry makes a put. The publisher keeps, from
 * its declaration, whether its session's publisher-admission-retry is on,
 * which stands for the session's life. In this order: the struct's size rule
 * and Z_ERR_INVALID for a member out of range; Z_ERR_NULL for a NULL
 * publisher; ZEXT_ERR_POLICY_OFF while the publisher's session has the
 * policy off; ZEXT_ERR_UNSUPPORTED when its engine cannot carry a retry out.
 * The payload is consumed on every path, and the options' moved values as the
 * upstream call consumes them; each refusal sends nothing. A NULL retry
 * states none, and the call is its upstream twin's. */
z_result_t zext_publisher_put_with_retry(const z_loaned_publisher_t *publisher,
                                         z_moved_bytes_t *payload,
                                         const z_publisher_put_options_t *options,
                                         const zext_admission_retry_t *retry);
z_result_t zext_publisher_delete_with_retry(
    const z_loaned_publisher_t *publisher,
    const z_publisher_delete_options_t *options,
    const zext_admission_retry_t *retry);
#endif

/* ---- A write filter answered link by link (matching-links) -------------- */

/* A publisher's or a querier's write filter answered link by link, as
 * zext_publisher_get_matching_links and zext_querier_get_matching_links
 * write it. matching: the links that are up whose peer declared what the
 * filter counts (a subscriber on the entity's key; for a querier a
 * queryable, a complete one where it asks for one); for a group, a member
 * of it. routed: the links a write of the entity (a get, for a querier)
 * goes to now: under write-filter-scope session every link of its set that
 * is up once the filter's one answer opens and none before, under link the
 * links of matching within its set and each group of the set the filters
 * do not ask, under off every link of its set that is up. The *_unnamed
 * flags say the same of the links no slot names. The session's own
 * entities are on no link: z_*_get_matching_status counts them. Sized: the
 * whole struct is its base. */
typedef struct zext_matching_links_t {
  size_t struct_size;
  zext_link_set_t matching;
  zext_link_set_t routed;
  bool matching_unnamed;
  bool routed_unnamed;
} zext_matching_links_t;

/* z_publisher_get_matching_status and z_querier_get_matching_status link by
 * link. Z_OK; Z_ERR_NULL for a NULL entity or out; Z_EINVAL for a
 * struct_size short of the struct; Z_ERR_SESSION_CLOSED once the entity's
 * session is closed; ZEXT_ERR_UNSUPPORTED for an engine that answers no
 * link apart. A refusal writes nothing. Present only in a build with the
 * matching-links capability. */
#if defined(WZ_FEATURE_MATCHING_LINKS) && WZ_FEATURE_MATCHING_LINKS == 1 && \
    defined(Z_FEATURE_QUERY) && Z_FEATURE_QUERY == 1
z_result_t zext_publisher_get_matching_links(
    const z_loaned_publisher_t *publisher, zext_matching_links_t *out);
z_result_t zext_querier_get_matching_links(const z_loaned_querier_t *querier,
                                             zext_matching_links_t *out);
#endif

/* ---- The set an entity was declared on (link-set-reads) ----------------- */

/* The set of links an entity was declared on: restricted is false for one its
 * door was handed no set (or its upstream twin declared), which reaches every
 * link, and links then names no slot. A publisher's set is the one every put
 * and delete of it that states none of its own is sent on, a querier's the one
 * every get of it is asked on. Sized: the whole struct is its base. */
typedef struct zext_entity_links_t {
  size_t struct_size;
  bool restricted;
  zext_link_set_t links;
} zext_entity_links_t;

/* One door per kind; a liveliness subscriber is read by the subscriber's.
 * Z_OK; Z_ERR_NULL for a NULL entity or out; Z_EINVAL for a struct_size short
 * of the struct; Z_ERR_SESSION_CLOSED once the entity's session is closed;
 * ZEXT_ERR_UNSUPPORTED for an engine that keeps no set. A refusal writes
 * nothing. Present only in a build with the link-set-reads capability. */
#if defined(WZ_FEATURE_LINK_SET_READS) && WZ_FEATURE_LINK_SET_READS == 1 && \
    defined(Z_FEATURE_QUERY) && Z_FEATURE_QUERY == 1 && \
    defined(Z_FEATURE_QUERYABLE) && Z_FEATURE_QUERYABLE == 1 && \
    defined(Z_FEATURE_LIVELINESS) && Z_FEATURE_LIVELINESS == 1
z_result_t zext_publisher_link_set(const z_loaned_publisher_t *publisher,
                                     zext_entity_links_t *out);
z_result_t zext_subscriber_link_set(const z_loaned_subscriber_t *subscriber,
                                      zext_entity_links_t *out);
z_result_t zext_queryable_link_set(const z_loaned_queryable_t *queryable,
                                     zext_entity_links_t *out);
z_result_t zext_querier_link_set(const z_loaned_querier_t *querier,
                                   zext_entity_links_t *out);
z_result_t zext_liveliness_token_link_set(
    const z_loaned_liveliness_token_t *token, zext_entity_links_t *out);
#endif

/* The set of links a key's declaration was told to
 * (zext_declare_keyexpr_on_links), read off the key itself, so a copy reads
 * the same and so does a key of a closed session: restricted is false for one
 * declared with no set. Z_OK; Z_ERR_NULL for a NULL key or out; Z_EINVAL for a
 * struct_size short of the struct; Z_ERR_INVALID for a key that holds no
 * declaration (a view, a key made with no session, an entity's key). A
 * refusal writes nothing. Present only in a build with the keyexpr-on-links
 * capability. */
#if defined(WZ_FEATURE_KEYEXPR_ON_LINKS) && WZ_FEATURE_KEYEXPR_ON_LINKS == 1
z_result_t zext_keyexpr_link_set(const z_loaned_keyexpr_t *keyexpr,
                                   zext_entity_links_t *out);
#endif

/* ---- A config's table of sets (entity-link-table) ----------------------- */

/* A table of a config that gives an entity its set when the call that
 * declares it states none (its upstream call, or a *_on_links door handed a
 * NULL set): the set of the FIRST row whose key expression includes the
 * entity's key; no such row leaves it with none. A publisher, a subscriber, a
 * queryable, a querier, a liveliness token and a liveliness subscriber; a put,
 * a get and a key expression declaration state their own sets.
 *
 * The rows are borrowed, not copied: they stay readable and unchanged in the
 * program's memory while the config or a session opened from it stands (a
 * static const array). A count of 0 takes the table back; a second call
 * replaces the first. Z_OK; Z_ERR_NULL for a NULL config, a NULL rows with a
 * count, or a NULL key; Z_ERR_INVALID for a key that is not a canonical key
 * expression and a set that names no slot. A refused call leaves the config
 * as it was. z_open refuses with Z_ERR_CONFIG_INVALID_VALUE a config with rows
 * whose session resolves entity-link-restriction off.
 *
 * The config's document may state the same rows (zext_config_document, in a
 * build with the config-document capability) as zext/entity-links, a list of
 * { key, links } whose links are the slots of the set as whole numbers:
 * { key: "lab/rig", links: [0, 2] }. A row this call would refuse, a slot past
 * 63 or named twice refuse the document. The config owns the rows it reads;
 * rows this call lends replace them, as a door's statement replaces the
 * document's, and z_open refuses the document's rows under the policy off as
 * it refuses lent ones. Present only in a build with the entity-link-table
 * capability. */
typedef struct zext_entity_links_row_t {
  const char *keyexpr;
  zext_link_set_t links;
} zext_entity_links_row_t;

#if defined(WZ_FEATURE_ENTITY_LINK_TABLE) && WZ_FEATURE_ENTITY_LINK_TABLE == 1
z_result_t zext_config_entity_links(z_loaned_config_t *config,
                                      const zext_entity_links_row_t *rows,
                                      size_t count);
#endif

/* ---- A closed key set (key-set-closed) ---------------------------------- */

#if defined(WZ_FEATURE_KEY_SET_CLOSED) && WZ_FEATURE_KEY_SET_CLOSED == 1
/* The keys a program's sessions handle, the entities it declares on them and
 * which of them a message on each key reaches, as the program lays them out:
 * every key's bytes joined in sorted byte order (UTF-8, not NUL-terminated)
 * and where each ends; key_count * 5 + 1 selection offsets, a key's five
 * cells in the kind order of the ZEXT_KEY_SET_* values, into the members, each
 * an entity's row; and the entity rows, ascending by kind and then key, each
 * declared once. A session whose key-set policy resolves closed takes a
 * peer's message, a key a peer declares, a reply and a local declaration only
 * as the set admits them: a declaration on a key outside the set answers
 * ZEXT_ERR_KEY_OUTSIDE_SET, one in a role the set does not declare on its key
 * ZEXT_ERR_KEY_ROLE_UNDECLARED. A closed session handed no set takes no key.
 * Sized: the whole struct is its base. Part of the unstable surface, and
 * present only in a build with the key-set-closed capability. */
#define ZEXT_KEY_SET_PUBLISHER 0
#define ZEXT_KEY_SET_SUBSCRIBER 1
#define ZEXT_KEY_SET_QUERYABLE 2
#define ZEXT_KEY_SET_QUERIER 3
#define ZEXT_KEY_SET_LIVELINESS_TOKEN 4

typedef struct zext_key_set_entity_t {
  uint8_t kind;
  uint16_t key;
} zext_key_set_entity_t;

typedef struct zext_key_set_t {
  size_t struct_size;
  const char *text;
  size_t text_len;
  const uint16_t *ends;
  size_t key_count;
  const uint16_t *offsets;
  size_t offset_count;
  const uint16_t *members;
  size_t member_count;
  const zext_key_set_entity_t *entities;
  size_t entity_count;
} zext_key_set_t;

/* Hand config the closed key set set lays out, judged whole at the call. The
 * arrays are borrowed, not copied: they stay readable and unchanged while the
 * config or a session opened from it stands (static const arrays). A NULL set
 * takes the set back; a second call replaces the first. Z_OK; Z_ERR_NULL for
 * a NULL config or a NULL array with a count; Z_EINVAL for a struct_size
 * short of the struct; Z_ERR_INVALID for text that is not UTF-8, a kind no
 * ZEXT_KEY_SET_* names, or arrays that are no table. A refused call leaves the
 * config as it was. z_open refuses with Z_ERR_CONFIG_INVALID_VALUE a config
 * with a set whose session resolves key-set open, and with
 * ZEXT_ERR_UNSUPPORTED a session the tokio engine opens with a set. */
z_result_t zext_config_key_set(z_loaned_config_t *config,
                                 const zext_key_set_t *set);
#endif /* WZ_FEATURE_KEY_SET_CLOSED */

/* ---- A token's state (token-state) ------------------------------------- */

#if defined(WZ_FEATURE_TOKEN_STATE) && WZ_FEATURE_TOKEN_STATE == 1
/* Where a liveliness token stands with the peers of the links it may use (its
 * set, every link for a token declared with none). PENDING: no such link is
 * up. OPENING: one that is up still owes its peer the token. ACTIVE: every
 * one that is up told its peer, one at least. CLOSED: its session is closed.
 * A later release may add a phase; read one you do not know as not ACTIVE.
 * There is no closing phase: an undeclaration takes the handle this reads
 * through. told names the links whose peer holds it, told_unnamed a link no
 * slot names; last_error is Z_ERR_TRANSPORT_TX_FAILED while a link that owes
 * it waits to send again a turn it refused, Z_OK otherwise. Sized: the whole
 * struct is its base. Part of the unstable surface, and present only in a
 * build with the token-state capability, apart from switch-doors: a program
 * reads a token's state without stating any set. */
typedef uint8_t zext_token_phase_t;
#define ZEXT_TOKEN_PENDING 0
#define ZEXT_TOKEN_OPENING 1
#define ZEXT_TOKEN_ACTIVE 2
#define ZEXT_TOKEN_CLOSED 3

typedef struct zext_liveliness_token_state_t {
  size_t struct_size;
  zext_token_phase_t phase;
  zext_link_set_t told;
  bool told_unnamed;
  z_result_t last_error;
} zext_liveliness_token_state_t;

/* Z_OK and the state (CLOSED included); Z_ERR_NULL for a NULL token or out;
 * Z_EINVAL for a struct_size short of the struct; ZEXT_ERR_UNSUPPORTED for an
 * engine that keeps no such record. A refusal writes nothing. */
z_result_t zext_liveliness_token_state(const z_loaned_liveliness_token_t *token,
                                         zext_liveliness_token_state_t *out);
#endif /* WZ_FEATURE_TOKEN_STATE */

/* ---- The replay cache (replay-cache) ----------------------------------- */

/* What each publisher of a message last sent, for a subscriber that arrives
 * later. Part of the unstable surface, and present only in a build with the
 * replay-cache capability.
 *
 * THE PUBLISHER keeps a ring of depth frames per instance of the message, in
 * the program's storage, each frame exactly as it was sent (a protection
 * header included), recorded before it is put and whether or not the put
 * succeeds. Serving declares a queryable on the message's key followed by the
 * program's suffix, which answers a query with every frame of every ring in
 * ascending (time, instance, sequence) order, from a snapshot taken when the
 * answer begins, then the final; an empty cache answers the final only. Under
 * the session's replay-reply-shape policy segmented, each frame is answered as
 * the pieces of a segment profile, every frame under the next transfer number.
 * Under replay-serve-holds-sends on, a put while an answer is served is held:
 * a periodic one as its instance's latest, an event in a queue of
 * max(1, depth/2) that gives up its oldest; they go out once the last answer
 * is over, oldest first, before any later put.
 *
 * THE SUBSCRIBER subscribes to the key, watches the session's peers for a
 * queryable declared on the suffixed key, and asks each such publisher once,
 * as it appears (addressed to it under the targeted-query policy, otherwise of
 * every node answering the key), at most max_in_flight at once. The replies
 * enter the receive path of the live samples: one receiving judge, which the
 * subscriber takes, judges both, and a reply that repeats the judge's baseline
 * frame, or is behind it by less than depth, is dropped. A round ends when
 * every query ended, or is abandoned when the progress deadline (from the last
 * reply) or the round deadline passes. Under replay-live-before-answer
 * hold-back, the live samples that arrive before the first round is over are
 * held in the program's store and handed on after its replies; under deliver,
 * as they arrive. A publisher whose queryable a link held before the
 * subscriber was made is asked all the same: the declaration watch tells
 * what each peer holds first.
 *
 * TIME is milliseconds: the program's own for a publisher's frames (it orders
 * an answer), and for a subscriber its clock in 32 bits that wrap, given in
 * the options, or the library's monotonic clock when it gives none; the
 * deadlines are judged by zext_replay_subscriber_poll.
 *
 * THREADS. Each door runs under the object's lock. A subscriber's callback
 * runs inside that lock, one sample at a time in the order the judge saw them,
 * on the thread the session hands the sample to or the one that polls, so it
 * must not call a door of its own subscriber. Keep the session (and a
 * publisher's publisher) until the object is dropped. */

#define ZEXT_REPLAY_SEND_PERIODIC 0
#define ZEXT_REPLAY_SEND_EVENT 1

/* What a put did. */
#define ZEXT_REPLAY_SENT 0
#define ZEXT_REPLAY_HELD 1
#define ZEXT_REPLAY_HELD_REPLACED 2      /* the instance's earlier held frame
                                              will not go out */
#define ZEXT_REPLAY_DEFERRED 3
#define ZEXT_REPLAY_DEFERRED_OVERWROTE 4 /* the queue gave up its oldest */

/* Where a publisher's cache stands. */
#define ZEXT_REPLAY_SERVING_IDLE 0
#define ZEXT_REPLAY_SERVING_ANSWERING 1
#define ZEXT_REPLAY_SERVING_RELEASING 2
#define ZEXT_REPLAY_NO_CACHE 255

/* Where a subscriber's round stands. */
#define ZEXT_REPLAY_ROUND_IDLE 0
#define ZEXT_REPLAY_ROUND_ASKING 1
#define ZEXT_REPLAY_ROUND_ANSWERING 2
#define ZEXT_REPLAY_ROUND_ABANDONED 3
#define ZEXT_REPLAY_ROUND_LIVE 4
#define ZEXT_REPLAY_NO_SUBSCRIBER 255

typedef struct zext_replay_shape_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  size_t frame_max;   /* the longest frame kept, at least 1 */
  uint32_t depth;     /* frames per instance, 1 to REPLAY_DEPTH_MAX */
  uint32_t instances; /* at least 1 */
} zext_replay_shape_t;

typedef struct zext_replay_publisher_counts_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  uint64_t recorded;
  uint64_t deferred_overwritten;
  uint64_t periodic_replaced;
  uint64_t answers;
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
  uint64_t first_transfer;
  size_t chunk_bytes;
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

/* The storage a cache of shape takes; 0 for a NULL shape, one with no depth,
 * instance or frame room, or one whose size overflows. */
#if defined(WZ_FEATURE_REPLAY_CACHE) && WZ_FEATURE_REPLAY_CACHE == 1
size_t zext_replay_publisher_storage_size(const zext_replay_shape_t *shape);

/* A cache of shape over storage, on session (whose policies and
 * REPLAY_DEPTH_MAX it reads once), putting the message on publisher. this_
 * holds the null state on every error; refusal may be NULL. Z_OK; Z_ERR_NULL
 * for a NULL argument; Z_ERR_SESSION_CLOSED; _Z_ERR_CONFIG_INVALID_VALUE (-89)
 * for a shape out of range (a depth past the session's REPLAY_DEPTH_MAX among
 * them) or storage too short, refusal saying why. */
z_result_t zext_replay_publisher_new(zext_owned_replay_publisher_t *this_,
                                       const z_loaned_session_t *session,
                                       const z_loaned_publisher_t *publisher,
                                       uint8_t *storage, size_t storage_len,
                                       const zext_replay_shape_t *shape,
                                       z_owned_string_t *refusal);

/* Record a frame sent at time_ms on instance, without putting it. Z_OK;
 * Z_EINVAL (-75) for no such instance or a frame past frame_max (nothing
 * recorded); Z_ERR_NULL. */
z_result_t zext_replay_publisher_record(
    const zext_loaned_replay_publisher_t *this_, size_t instance,
    uint64_t time_ms, const uint8_t *frame, size_t len);

/* Record a frame and put it, or hold it while an answer is served under
 * replay-serve-holds-sends; dispatch (may be NULL) says which. Under
 * segmented the frame goes out as the pieces of the serve door's profile, so
 * such a cache puts nothing before it serves. Z_OK when put or held; the
 * put's code when it failed (the frame is recorded); Z_EINVAL for no such
 * instance, a frame past frame_max, an unknown kind, or a segmented cache that
 * does not serve yet (nothing recorded); Z_ERR_NULL. */
z_result_t zext_replay_publisher_put(
    const zext_loaned_replay_publisher_t *this_, size_t instance,
    uint64_t time_ms, const uint8_t *frame, size_t len, uint8_t kind,
    uint8_t *dispatch);

/* No segment profile, chunks of 0 bytes. */
void zext_replay_serve_options_default(zext_replay_serve_options_t *this_);

/* Declare the cache's queryable on keyexpr followed by suffix. options may be
 * NULL under frame-per-sample. Z_OK; Z_ERR_NULL; Z_EINVAL for text that is not
 * UTF-8, a cache that serves already, or a chunk of 0 under segmented;
 * Z_ERR_INVALID for a suffixed key that is no key expression;
 * _Z_ERR_CONFIG_INVALID_VALUE for a segment profile or values refused;
 * otherwise what z_declare_queryable answers. */
z_result_t zext_replay_publisher_serve(
    const zext_loaned_replay_publisher_t *this_,
    const z_loaned_keyexpr_t *keyexpr, const char *suffix,
    const zext_replay_serve_options_t *options, z_owned_string_t *refusal);

/* ZEXT_REPLAY_SERVING_*, or ZEXT_REPLAY_NO_CACHE. */
uint8_t zext_replay_publisher_phase(
    const zext_loaned_replay_publisher_t *this_);
z_result_t zext_replay_publisher_counts(
    const zext_loaned_replay_publisher_t *this_,
    zext_replay_publisher_counts_t *out);

const zext_loaned_replay_publisher_t *zext_replay_publisher_loan(
    const zext_owned_replay_publisher_t *this_);
zext_moved_replay_publisher_t *zext_replay_publisher_move(
    zext_owned_replay_publisher_t *this_);
/* Undeclares the queryable; the storage is the program's again on return. */
void zext_replay_publisher_drop(zext_moved_replay_publisher_t *this_);
void zext_internal_replay_publisher_null(
    zext_owned_replay_publisher_t *this_);
bool zext_internal_replay_publisher_check(
    const zext_owned_replay_publisher_t *this_);
#endif /* WZ_FEATURE_REPLAY_CACHE */

/* One row of a subscriber's table of publishers. Its size is fixed with this
 * header, as zext_stream_slot_t's is. */
typedef struct zext_replay_publisher_slot_t {
  uint64_t _opaque[4];
} zext_replay_publisher_slot_t;

/* The program's clock: writes the milliseconds of a monotonic source and
 * returns 0, or returns anything else when it cannot say what time it is. */
typedef int8_t zext_replay_clock_fn(void *context, uint32_t *now_ms);

/* One sample handed to the program: 136 bytes on a 64-bit target. It and the
 * frame it points to are valid only for the call; struct_size states the
 * bytes the library filled (THE STRUCTS A CALLBACK IS HANDED, at
 * zext_decl_event_t). */
typedef struct zext_replay_sample_t {
  size_t struct_size;
  const uint8_t *frame;
  size_t len;
  zext_e2e_verdict_t verdict; /* zero but its struct_size when judged is 0 */
  uint8_t from_replay;          /* 1 for a reply, 0 for a live sample */
  uint8_t judged;               /* 0 when stream is none the receiver has */
  uint8_t zid_len;              /* the replying publisher; 0 when live */
  uint8_t reserved;
  uint8_t zid[16];
} zext_replay_sample_t;

typedef void zext_replay_deliver_fn(void *context,
                                      const zext_replay_sample_t *sample);
typedef void zext_replay_drop_fn(void *context);

typedef struct zext_replay_subscriber_options_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  zext_replay_publisher_slot_t *slots; /* at least one row */
  size_t slot_count;
  uint8_t *held;    /* under hold-back: cells of 4 + held_cell bytes */
  size_t held_len;
  size_t held_cell; /* the longest live sample held */
  size_t depth;     /* the publishers' ring depth, at least 1 */
  size_t max_in_flight; /* 0: no bound of its own; never above
                           QUERIER_MAX_PENDING_QUERIES (0: none) */
  size_t stream;    /* the receiver's stream (0 under sender keying) */
  uint32_t progress_ms; /* 1 to 2147483647, no default */
  uint32_t round_ms;    /* 1 to 2147483647, no default */
  zext_replay_clock_fn *clock; /* NULL: the library's clock */
  void *clock_context;
  const char *segment_profile; /* under segmented: the pieces' profile (JSON,
                                  BORROWED); not read otherwise */
} zext_replay_subscriber_options_t;

typedef struct zext_replay_subscriber_counts_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  uint64_t late_replies;
  uint64_t unknown_replies;
  uint64_t duplicates;
  uint64_t stale;
  uint64_t held;
  uint64_t table_full;
  uint64_t abandoned;
  uint64_t frames_given_up; /* segmented: a piece never came */
  uint64_t unjoined_pieces; /* segmented: not a piece, bad CRC, no place */
  uint64_t declarations_lost; /* added in minor version 3: declarations of the
                                 publishers' queryables the watch lost
                                 (ZEXT_DECL_LOST); not zero, the rounds may
                                 miss a publisher or wait on one that went */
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

/* No storage, a depth of 1, the querier's bound, stream 0, the library's
 * clock, and no deadlines. */
#if defined(WZ_FEATURE_REPLAY_CACHE) && WZ_FEATURE_REPLAY_CACHE == 1
void zext_replay_subscriber_options_default(
    zext_replay_subscriber_options_t *this_);

/* A replay subscriber of keyexpr on session, watching for keyexpr followed by
 * suffix, judging by receiver (taken), handing each sample to deliver. The
 * receiver and context are taken on every path: on a refusal the receiver is
 * dropped and drop(context) runs before this returns. Z_OK; Z_ERR_NULL;
 * Z_ERR_SESSION_CLOSED; Z_EINVAL (-75) for an option out of range;
 * Z_ERR_INVALID for a suffixed key that is no key expression; under
 * replay-reply-shape segmented, Z_ERR_NULL for no segment_profile and
 * _Z_ERR_CONFIG_INVALID_VALUE for one refused; otherwise what declaring the
 * subscription or the watch answers. Under segmented every payload, live or
 * replied, is joined from its pieces before it is judged; a frame with a
 * piece missing is given up and counted. The replies to each query are
 * joined apart from every other query's, so a publisher may number the
 * transfers of each answer from the same first number or on from its last
 * answer: both are joined alike, and a frame two answers carry is told by
 * its counter, never by its transfer number. */
z_result_t zext_replay_subscriber_new(
    zext_owned_replay_subscriber_t *this_, const z_loaned_session_t *session,
    const z_loaned_keyexpr_t *keyexpr, const char *suffix,
    zext_moved_e2e_receiver_t *receiver,
    const zext_replay_subscriber_options_t *options,
    zext_replay_deliver_fn *deliver, zext_replay_drop_fn *drop,
    void *context);

/* Judge the deadlines now and hand on what an ended round released. */
z_result_t zext_replay_subscriber_poll(
    const zext_loaned_replay_subscriber_t *this_);
/* ZEXT_REPLAY_ROUND_*, or ZEXT_REPLAY_NO_SUBSCRIBER. */
uint8_t zext_replay_subscriber_phase(
    const zext_loaned_replay_subscriber_t *this_);
z_result_t zext_replay_subscriber_counts(
    const zext_loaned_replay_subscriber_t *this_,
    zext_replay_subscriber_counts_t *out);

const zext_loaned_replay_subscriber_t *zext_replay_subscriber_loan(
    const zext_owned_replay_subscriber_t *this_);
zext_moved_replay_subscriber_t *zext_replay_subscriber_move(
    zext_owned_replay_subscriber_t *this_);
/* Nothing is handed on after this returns; drop(context) has run. */
void zext_replay_subscriber_drop(zext_moved_replay_subscriber_t *this_);
void zext_internal_replay_subscriber_null(
    zext_owned_replay_subscriber_t *this_);
bool zext_internal_replay_subscriber_check(
    const zext_owned_replay_subscriber_t *this_);
#endif /* WZ_FEATURE_REPLAY_CACHE */

/* ---- Declarations told again ------------------------------------------- */

/* Tell the peer of every link of the session that is up everything the
 * session holds again (its subscriptions, queryables, tokens and interests),
 * as a link that has just come up is told, at the pace the session states.
 * Nothing the session holds changes: each entity keeps its id and its route.
 * For a program that holds that a peer lost declarations the session made.
 * Part of the unstable surface.
 *
 * The number of links told (0 when none is up), Z_ERR_SESSION_CLOSED for a
 * closed session, ZEXT_ERR_UNSUPPORTED when the session's engine keeps no
 * record of what it declared, Z_ERR_NULL for a null session. */
#if defined(WZ_FEATURE_REDECLARE) && WZ_FEATURE_REDECLARE == 1
z_result_t zext_redeclare(const z_loaned_session_t *session);
#endif

/* The same telling narrowed to one entity: the peer of every link that is up
 * and that the entity's links admit (its link set, when it was declared on
 * one) is told the entity's declaration again, under its id. A link whose own
 * telling of the session's declarations has not reached the entity is told it
 * by that telling, and is not counted. Nothing the session holds changes.
 *
 * The number of links told (0 when none is up), Z_ERR_INVALID for an entity
 * whose declaration no longer stands, Z_ERR_SESSION_CLOSED for an entity of a
 * closed session, ZEXT_ERR_UNSUPPORTED when the session's engine keeps no
 * record of what it declared, Z_ERR_NULL for a NULL entity. */
#if defined(WZ_FEATURE_REDECLARE) && WZ_FEATURE_REDECLARE == 1
z_result_t zext_subscriber_redeclare(const z_loaned_subscriber_t *subscriber);
#if defined(Z_FEATURE_QUERYABLE) && Z_FEATURE_QUERYABLE == 1
z_result_t zext_queryable_redeclare(const z_loaned_queryable_t *queryable);
#endif
#if defined(Z_FEATURE_LIVELINESS) && Z_FEATURE_LIVELINESS == 1
z_result_t zext_liveliness_token_redeclare(
    const z_loaned_liveliness_token_t *token);
#endif
#endif

/* The conformance digest of this build, read from the configuration it
 * was built with: "sha256:" and 64 lowercase hex digits, NUL-terminated and
 * static. It is the digest of the conformance statement of the configuration
 * the library was built with (build-statement.json in a package: every
 * capability of the ABI and whether the build has it, every limit and policy
 * value), so a
 * tester holding a statement can tell whether this library is that build.
 * In a build with the conformance-digest capability (on in a build that
 * names nothing, off in the zenoh-pico preset). */
#if defined(WZ_FEATURE_CONFORMANCE_DIGEST) && WZ_FEATURE_CONFORMANCE_DIGEST == 1
const char *zext_conformance_digest(void);
#endif

/* ---- Key ids every node of a deployment shares (shared-key-ids) ---- */

/* Hand config the key ids every node of the deployment shares: count
 * entries, entry i the id ids[i] and the key expression keys[i], a
 * NUL-terminated UTF-8 string. The session z_open makes of the config holds
 * the dictionary: it reads an id the dictionary names though its peer never
 * declared it, declares no key expression under one of its ids, and names a
 * key by one as its key-wire-form policy says (shared: the key's id, or the
 * id of the longest entry that ends at one of its slashes followed by the
 * rest, whichever is cheaper than the whole key). A count of 0 takes back a
 * dictionary handed before. Every node of the deployment must hand the same
 * dictionary; a peer without it cannot read a key named by one of its ids.
 * The config's document may state the same as zext/key-ids
 * (zext_config_document): a dictionary handed here replaces the
 * document's, a form stated for an endpoint here replaces the document's
 * for that endpoint, and what is not stated here is the document's.
 * Part of the unstable surface, and present only in a build with the
 * shared-key-ids capability.
 *
 * Z_OK; Z_ERR_NULL for a NULL config, a NULL array with entries, or a NULL
 * key; Z_ERR_INVALID for a key that is not UTF-8 or not a canonical key
 * expression, an id of 0, and an id or a key named twice. A refused call
 * leaves the config as it was.
 *
 * z_open then refuses with Z_ERR_INVALID a session whose key-wire form, or
 * the form stated for one of its endpoints, is shared and whose config
 * states no dictionary, and with Z_ERR_OVERFLOW a dictionary of more entries
 * than the session's MAX_SHARED_KEY_IDS: the build's, or the value the
 * config's document states under zext/limits. */
#if defined(WZ_FEATURE_SHARED_KEY_IDS) && WZ_FEATURE_SHARED_KEY_IDS == 1
z_result_t zext_config_key_ids(z_loaned_config_t *config,
                                 const uint16_t *ids,
                                 const char *const *keys, size_t count);

/* State the key-wire form of the link to locator apart from the session's:
 * form is "declared", "shared" or "literal", as the key-wire-form policy
 * names its values, and locator an endpoint the config dials or listens on,
 * written as the config writes it. A link whose endpoint no statement names
 * takes the session's form; a second statement for one endpoint replaces the
 * first. A link is named by its endpoint because the peer's zid is not known
 * before the handshake. Part of the unstable surface, and present only in a
 * build with the shared-key-ids capability.
 *
 * Z_OK; Z_ERR_NULL for a NULL config, locator or form; Z_ERR_INVALID for text
 * that is not UTF-8, an empty locator, or a form the policy has no value of;
 * ZEXT_ERR_POLICY_OFF for a form the build's domain of key-wire-form leaves
 * out. A refused call leaves the config as it was. */
z_result_t zext_config_key_wire_form_for(z_loaned_config_t *config,
                                           const char *locator,
                                           const char *form);
#endif /* WZ_FEATURE_SHARED_KEY_IDS */

/* ---- What one link is opened with (link-settings) ---- */

/* What one link is opened with apart from the session's, stated for its
 * endpoint: the locator the config dials (Z_CONFIG_CONNECT_KEY), listens on or
 * joins (Z_CONFIG_LISTEN_KEY), written as the config writes it. A link accepted
 * on a listener takes its listener's statement, a group's conduits their
 * endpoint's. The struct is sized by the program, struct_size first, and zero
 * is every member's default: the session's width (its sn-resolution policy),
 * the config's carrier (the program's transport when zext_config_transport
 * handed one, else the system's sockets), the origin the session derives.
 *
 * sn_resolution is the width of the sequence numbers the link offers: in the
 * InitSyn it dials with, the InitAck it answers with (the smaller of its own
 * and the peer's, as zenoh's acceptor answers) and the Join of a group. The
 * handshake's rules are zenoh's: a dialler refuses an InitAck wider than its
 * InitSyn, and a group member refuses a Join of another width.
 * initial_sn, when initial_sn_stated is 1, is the link's first sequence
 * number: the origin its OpenSyn or OpenAck announces, projected onto the
 * negotiated ring as zenoh projects the one it derives (initial_sn & ring),
 * and where every conduit of a group starts. The rings are 0x7F, 0x3FFF,
 * 0x0FFFFFFF and 2^63 - 1. carrier names the stack the link rides. Present in
 * a build with the link-settings capability (WZ_FEATURE_LINK_SETTINGS of the
 * config.h of the library's build); part of the unstable surface. */
#if defined(WZ_FEATURE_LINK_SETTINGS) && WZ_FEATURE_LINK_SETTINGS == 1
typedef uint8_t zext_sn_resolution_t;
#define ZEXT_SN_RESOLUTION_SESSION 0 /* the session's: its sn-resolution */
#define ZEXT_SN_RESOLUTION_BITS_8 1
#define ZEXT_SN_RESOLUTION_BITS_16 2
#define ZEXT_SN_RESOLUTION_BITS_32 3
#define ZEXT_SN_RESOLUTION_BITS_64 4

typedef uint8_t zext_link_carrier_t;
#define ZEXT_LINK_CARRIER_CONFIG 0  /* the program's transport if handed one */
#define ZEXT_LINK_CARRIER_SYSTEM 1  /* the system's sockets */
#define ZEXT_LINK_CARRIER_PROGRAM 2 /* the program's transport */

typedef struct zext_link_settings_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  zext_sn_resolution_t sn_resolution;
  zext_link_carrier_t carrier;
  uint8_t initial_sn_stated; /* 1: initial_sn is the link's first number */
  uint8_t reserved[5];       /* zero */
  uint64_t initial_sn;
} zext_link_settings_t;

/* Fill in the default statement, no further than its struct_size: the
 * session's width, the config's carrier, the derived origin. */
void zext_link_settings_default(zext_link_settings_t *settings);

/* State what the link to locator is opened with: settings replaces whatever
 * was stated for the endpoint before, whole, every member judged first; no
 * member of an earlier statement survives.
 *
 * Z_OK; Z_ERR_NULL for a NULL config, locator or settings; Z_EINVAL for a
 * struct_size under the struct; ZEXT_ERR_UNSUPPORTED for a longer one with a
 * byte set past this library's, and for ZEXT_LINK_CARRIER_PROGRAM in a build
 * without the app-transport capability; Z_ERR_INVALID for a locator that is
 * empty or not UTF-8, a width or carrier code no constant names, an
 * initial_sn_stated other than 0 or 1, a reserved byte set, and an origin past
 * the ring of the width the same statement states; ZEXT_ERR_POLICY_OFF for a
 * width the build's sn-resolution domain leaves out;
 * _Z_ERR_SYSTEM_OUT_OF_MEMORY when the heap has no room for a new endpoint.
 * A refused call leaves the config as it was, the earlier statement included.
 *
 * z_open then refuses, before anything is bound or dialled, with
 * _Z_ERR_CONFIG_INVALID_VALUE a statement whose endpoint the config neither
 * dials nor listens on, an origin past the ring of the session's width when
 * the statement leaves the width to the session, and the program's transport
 * stated for a link of a config handed none; a link a statement moves to the
 * system's sockets or to the program's transport is judged as the same
 * locator over that stack is. ZEXT_ERR_UNSUPPORTED from z_open on the tokio
 * engine for any statement. The cooperative engine opens a session whose
 * links ride both stacks over both, each link on the stack it states. */
z_result_t zext_config_link_settings(z_loaned_config_t *config,
                                       const char *locator,
                                       const zext_link_settings_t *settings);
#endif

/* ================================================ the periodic run API
 *
 * This section states the order in which a program that runs its own
 * scheduler calls zenoh-pico's run API on the pico C ABI, and what each call
 * does on each engine (the example periodic.c runs it). Its one door of this
 * library's own, declared at its end, steps a session the program opened
 * without its read task.
 *
 *   1 open       z_open. Multi-threaded arm: the read task starts with the
 *                session unless the open options say not to.
 *   2 tasks      Multi-threaded: zp_start_read_task if the open did not; a
 *                program may open without it, declare, then start it.
 *                zp_start_lease_task / zp_stop_lease_task answer Z_OK and do
 *                nothing, as in zenoh-pico 1.10. Single-threaded: no task.
 *   3 declare    A subscriber the program reads on its own thread hands its
 *                samples to a ring or fifo channel; the program pulls with
 *                the channel's try_recv until Z_CHANNEL_NODATA.
 *   4 each cycle zp_batch_start, the cycle's puts, zp_batch_flush: the puts
 *                leave together at the flush, and the window stays open.
 *                Single-threaded: then zp_spin_once; multi-threaded and
 *                opened without the read task: then zext_session_step.
 *                Then pull the channels.
 *                Then wait for the cycle's absolute deadline (z_clock_now,
 *                z_clock_advance_ms) with z_condvar_wait_until or a sleep.
 *   5 end        zp_batch_stop, the undeclarations, zp_stop_read_task if
 *                wanted, z_close.
 *
 * THE TWO ENGINES. The cooperative engine does the single-threaded arm's work
 * in the calls: zp_read and zp_spin_once read and run the callbacks on the
 * caller's thread, zp_send_keep_alive sends one. The tokio engine reads,
 * keeps the lease and runs the callbacks on a thread of its own in either arm:
 * its zp_read, zp_send_keep_alive and zp_spin_once answer for a live session
 * and do no work, and its zp_send_join asks a joined group for a Join. A
 * program built for the single-threaded arm's promise that callbacks run only
 * inside its own calls therefore locks what its callbacks share, or reads
 * through channels, when its library runs the tokio engine. In the
 * multi-threaded arm zenoh-pico has no call that steps
 * the session on the program's thread: the program sends and pulls, the read
 * task does the rest. The cooperative engine has one, zext_session_step: a
 * library carries both ways, and the program picks one at each open. */

/* This library's own result code of the step, outside zenoh-pico's codes. */
#define ZEXT_ERR_READ_TASK_RUNS (-26) /* the session's read task runs and
                                           steps it: nothing was read */

/* One step of a session the program runs on its own cycle, on the calling
 * thread: the session reads what its links hold, waiting for input at most
 * timeout_ms milliseconds (0: only what is ready now; the session's own wait
 * on a quiet link bounds it as well), keeps each lease, dials a lost link
 * again, runs what is due, and hands what it read to the callbacks before the
 * call returns. The program picks it at the open: z_open with
 * auto_start_read_task false in its z_open_options_t, then a step each cycle
 * where the read task would run. Steps made from two threads at once each
 * step the session, and each sample is handed out once. Declared in the
 * multi-threaded arm only, whose read task it stands in for.
 *
 * Z_OK once the step ran; ZEXT_ERR_READ_TASK_RUNS while the session's read
 * task runs (the open started it, or zp_start_read_task did since), nothing
 * read; Z_ERR_SESSION_CLOSED for a closed session; ZEXT_ERR_UNSUPPORTED on
 * the tokio engine, which runs the session on a thread of its own; Z_ERR_NULL
 * for a NULL session. */
#if defined(Z_FEATURE_MULTI_THREAD) && Z_FEATURE_MULTI_THREAD == 1 && \
    defined(WZ_FEATURE_SESSION_STEP) && WZ_FEATURE_SESSION_STEP == 1
z_result_t zext_session_step(const z_loaned_session_t *session,
                               uint32_t timeout_ms);
#endif

/* THE DRIVE OF A SESSION, chosen at the open.
 * By default the library drives a session: its read task reads, keeps the
 * lease and the keep-alive, dials a lost link again and runs the callbacks.
 * A config given ZEXT_DRIVE_APPLICATION opens a session the application
 * drives instead, on the cooperative engine:
 *
 *   the open     starts no read task, whatever its options say, and only
 *                begins the dial: it returns Z_OK with the link not up yet,
 *                and the steps that follow complete the handshake. A config
 *                that names no locator, which an open would scout for, is
 *                refused with ZEXT_ERR_UNSUPPORTED.
 *   a listener   (stream or datagram) whose open the program answers
 *                WOULD_BLOCK is under way as a dial is: the open returns
 *                Z_OK, and the first step after the program reports it
 *                CONNECTED listens on it. Until then it is not listed as
 *                listening, and a dial no endpoint answers rests on it only
 *                while it may still listen.
 *   a group      whose join (ZEXT_LINK_GROUP) the program answers
 *                WOULD_BLOCK is under way too: the open returns Z_OK, and
 *                nothing is sent to the group, nor is it a transport, before
 *                the program reports it CONNECTED; the step after that sends
 *                its first JOIN.
 *   a refusal    of any of them is judged by one rule. A listener or a
 *                group, both listen locators to zenoh-pico, that the program
 *                refuses at the open or after it is opened again at the pace
 *                of the open's listen persistence
 *                (Z_CONFIG_LISTEN_TIMEOUT_KEY), counted from its first
 *                refusal; once that time is over, or at once where it tries
 *                nothing again, the open fails, or the step that hears it
 *                ends the session, where the open requires its listen
 *                locators (Z_CONFIG_LISTEN_EXIT_ON_FAILURE_KEY, on by
 *                default) or nothing else is left to listen on, dial or join;
 *                otherwise it is passed over and never opened again. A dial
 *                that never came up and that the program refuses, at the open
 *                or after it, is judged by the same rule read for the connect
 *                locators: it is dialled again at the pace of the open's
 *                connect persistence (Z_CONFIG_CONNECT_TIMEOUT_KEY), counted
 *                from the open; once that time is over, or at once where it
 *                tries nothing again, the open fails, or the step that hears
 *                it ends the session, where the open requires its connect
 *                locators (Z_CONFIG_CONNECT_EXIT_ON_FAILURE_KEY, on by default
 *                for a client) or nothing else is left to listen on or join;
 *                otherwise it is passed over and never dialled again. A group
 *                reported CLOSED while the open is under way fails the open
 *                as a group whose link did not open. A step that ends the
 *                session so answers Z_ERR_SESSION_CLOSED, as every step after
 *                it does. Where Z_CONFIG_LISTEN_TIMEOUT_KEY is -1 the tries
 *                never end, so an open whose listener or group the program
 *                keeps refusing does not return, as zenoh-pico's does not.
 *   the thread   that called z_open is the session's drive thread. Every call
 *                the library makes into the program's transport (open, send,
 *                close, drained) is made on it, inside a call of the
 *                application's; a send another thread makes is held and
 *                written at the next step. A step, zext_session_step, and
 *                z_close are refused on any other thread with
 *                ZEXT_ERR_NOT_DRIVE_THREAD, and a step from inside a step or
 *                a transport call with ZEXT_ERR_STEP_REENTERED. Drop the
 *                session on its drive thread too.
 *   no call      waits for a transport event: a step waits for nothing, a
 *                send the transport cannot take now is held up to the link's
 *                bound and refused past it, and the close offers its Close
 *                once.
 *   before the   session holds a transport (a link up, a listener that
 *   transport    listens, or a group joined), a declaration is kept and
 *                declared once a link comes up; a put, a delete or a get is
 *                refused with Z_ERR_TRANSPORT_NOT_AVAILABLE, and nothing of
 *                it is sent. A session that only joins a group takes writes
 *                from the step that sent the group its first JOIN.
 *   unstepped,   the session reads nothing and sends no keep-alive: a peer
 *                ends it when its lease runs out, and the next step dials
 *                again. Step it at least once per keep-alive interval.
 *
 * zp_start_read_task on such a session answers ZEXT_ERR_APP_DRIVEN. A session
 * the library drives is refused (ZEXT_ERR_NOT_DRIVE_THREAD) a transport that
 * an application-driven session holds bound to its drive thread. */
#if defined(Z_FEATURE_MULTI_THREAD) && Z_FEATURE_MULTI_THREAD == 1
#define ZEXT_ERR_APP_DRIVEN (-27)       /* no read task drives this session */
#define ZEXT_ERR_NOT_DRIVE_THREAD (-28) /* not the session's drive thread */
#define ZEXT_ERR_STEP_REENTERED (-29)   /* a step inside a step or a transport
                                           call */
#endif

#if defined(Z_FEATURE_MULTI_THREAD) && Z_FEATURE_MULTI_THREAD == 1 && \
    defined(WZ_FEATURE_CONFIG_DRIVE) && WZ_FEATURE_CONFIG_DRIVE == 1
typedef uint8_t zext_drive_t;
#define ZEXT_DRIVE_LIBRARY 0     /* the read task drives it (default) */
#define ZEXT_DRIVE_APPLICATION 1 /* the application steps it */

/* Z_OK; Z_ERR_NULL for a NULL config; Z_EINVAL for a value that is neither;
 * ZEXT_ERR_UNSUPPORTED for ZEXT_DRIVE_APPLICATION on the tokio engine. A
 * second call replaces the first. */
z_result_t zext_config_drive(z_loaned_config_t *config, zext_drive_t drive);
#endif

#if defined(Z_FEATURE_MULTI_THREAD) && Z_FEATURE_MULTI_THREAD == 1 && \
    defined(WZ_FEATURE_SESSION_STEP) && WZ_FEATURE_SESSION_STEP == 1

/* What a step did and left, sized by the program (SIZED STRUCTS, at the top
 * of this file): 24 bytes on a 64-bit target, 20 on a 32-bit one. next_due_ms
 * is how long the session can go unstepped, in milliseconds of its clock (its
 * time base's when the config names one): 0 with input held for the next
 * step, UINT32_MAX with nothing due; a program sleeps until then, or until
 * its own work or its transport's input, and steps again. sends_not_made counts the datagrams not sent since
 * the last report because another thread than the drive thread made them;
 * writes_not_sent the puts, deletes and gets refused since the last report
 * for want of a transport; faces_up the links up after the step, each link
 * whose handshake completed and each group joined, above 0 once an
 * application-driven open that dials or joins is done. */
typedef struct zext_session_step_report_t {
    size_t struct_size;
    uint32_t next_due_ms;
    uint32_t sends_not_made;
    uint32_t writes_not_sent;
    uint16_t faces_up;
    uint16_t reserved; /* zero */
} zext_session_step_report_t;

/* zext_session_step, and what the step did and left written to report (only
 * with Z_OK, no further than its struct_size): set struct_size first,
 * e.g. zext_session_step_report_t r = {.struct_size = sizeof r};. Its answers
 * are zext_session_step's, Z_ERR_NULL for a NULL report, and Z_EINVAL for a
 * struct_size short of the struct, the session not stepped then. */
z_result_t zext_session_step_report(const z_loaned_session_t *session,
                                    uint32_t timeout_ms,
                                    zext_session_step_report_t *report);

/* The tasks of a session, run on threads the program makes. The cooperative
 * engine runs one task per session, its read task ("read"), which reads
 * every link of the session, keeps each lease, dials a lost link again and
 * runs what is due; a session the application drives runs none. A program
 * that places its threads itself arms the task before it makes the thread,
 * and on that thread runs it until it is told to stop (zp_stop_read_task,
 * z_close, the session's drop), which waits for the run to return; a program
 * that could not make its thread withdraws the arm. Once run has returned the
 * library holds nothing of the thread. Every door answers _Z_ERR_NULL for a
 * NULL session or out, Z_EINVAL for an index past the count, and
 * ZEXT_ERR_UNSUPPORTED on the tokio engine. */

/* How many tasks session runs, in out: 1, or 0 when the application drives
 * it. */
z_result_t zext_session_task_count(const z_loaned_session_t *session,
                                   size_t *out);

/* The name of task index, a static string of the library, in out. */
z_result_t zext_session_task_name(const z_loaned_session_t *session,
                                  size_t index, const char **out);

/* Arm task index for a thread the program makes. Z_OK; ZEXT_ERR_APP_DRIVEN
 * for a session the application drives; ZEXT_ERR_READ_TASK_RUNS while the
 * library's read task runs or the task is armed already;
 * Z_ERR_SESSION_CLOSED for a closed session. */
z_result_t zext_session_task_arm(const z_loaned_session_t *session,
                                 size_t index);

/* Run armed task index on the calling thread until it is told to stop or the
 * session ends. Z_OK once the run ended, also for a task stopped before its
 * run began; Z_EINVAL for a task not armed or run already;
 * Z_ERR_SESSION_CLOSED for a session closed before the run began. */
z_result_t zext_session_task_run(const z_loaned_session_t *session,
                                 size_t index);

/* Withdraw the arm of task index. Z_OK; Z_EINVAL for a task not armed or
 * whose run has begun. */
z_result_t zext_session_task_cancel(const z_loaned_session_t *session,
                                    size_t index);
#endif

/* The rows of a session's queryables kept for history caches (an advanced
 * publisher's cache, a replay publisher's). A build that states
 * MAX_HISTORY_QUERYABLES keeps that many rows at each open, beside
 * MAX_QUERYABLES: a cache's queryable takes one while the session's share of
 * them has one free, and otherwise a row of MAX_QUERYABLES, as every cache's
 * does where none is kept; an application's queryable never takes one. The
 * share is every kept row at the open. This states the share from now on: a
 * lower share keeps the caches declared, and the kept rows it no longer covers
 * stay out of an application's reach. Z_OK; _Z_ERR_NULL for a NULL session;
 * Z_EINVAL for a share past the rows kept, nothing changed;
 * Z_ERR_SESSION_CLOSED for a closed session; ZEXT_ERR_UNSUPPORTED on the
 * tokio engine, which keeps no row for caches. */
#if defined(Z_FEATURE_QUERYABLE) && Z_FEATURE_QUERYABLE == 1
z_result_t zext_session_history_queryables(const z_loaned_session_t *session,
                                           size_t share);
#endif

#if defined(Z_FEATURE_MULTI_THREAD) && Z_FEATURE_MULTI_THREAD == 1 && \
    defined(WZ_FEATURE_TRANSMIT_HOLD) && WZ_FEATURE_TRANSMIT_HOLD == 1
/* For a test: with hold true, take the transmit admission of every link of
 * the session up now (the place each send on the link holds), on the calling
 * thread, waiting at most timeout_ms in all for one another send holds (0: one
 * try of each); a put of another thread then finds its links held, as one
 * behind a slow writer does, and answers as its congestion control says. With
 * hold false, let go of it, from the thread that took it. A link that comes up
 * after the take is not held. The holding thread makes no send of its own on
 * the session meanwhile (a blocking put, a declaration would wait for its own
 * hold); its close of the session lets go of the hold first. Z_OK;
 * Z_ERR_GENERIC when a link was not taken in time, none then held;
 * Z_ERR_INVALID for a take while a hold is held, a let go with none held or
 * from another thread; Z_ERR_SESSION_CLOSED; ZEXT_ERR_UNSUPPORTED where the
 * engine keeps no such hold (the tokio engine, the single-threaded arm);
 * Z_ERR_NULL for a NULL session. */
z_result_t zext_session_hold_transmit(const z_loaned_session_t *session,
                                      bool hold, uint32_t timeout_ms);
#endif

#if defined(WZ_FEATURE_OPEN_DECLARED) && WZ_FEATURE_OPEN_DECLARED == 1
/* The kinds of entity a zext_declaration_t names: each element's callback,
 * options and entity point at that kind's moved closure, options and owned
 * handle, as its declare door takes them: a subscriber's
 * z_moved_closure_sample_t, z_subscriber_options_t and z_owned_subscriber_t;
 * a queryable's z_moved_closure_query_t, z_queryable_options_t and
 * z_owned_queryable_t; a publisher's z_publisher_options_t and
 * z_owned_publisher_t; a token's z_liveliness_token_options_t and
 * z_owned_liveliness_token_t. A publisher and a token take no callback. */
#define ZEXT_DECLARE_SUBSCRIBER 0
#define ZEXT_DECLARE_QUERYABLE 1
#define ZEXT_DECLARE_PUBLISHER 2
#define ZEXT_DECLARE_TOKEN 3

/* One entity of a session opened with its declarations. Sized by the program
 * as the structs above are: every element states sizeof the struct it was
 * compiled with, the same in every element. options NULL takes the kind's
 * defaults. */
typedef struct zext_declaration_t {
    size_t struct_size;
    uint8_t kind; /* ZEXT_DECLARE_* */
    const z_loaned_keyexpr_t *keyexpr;
    void *callback;
    void *options;
    void *entity;
} zext_declaration_t;

/* z_open, with every entity of the count elements of declarations declared
 * into the session before any of its links is opened, so each link's first
 * telling of the session's declarations carries the whole set; each element's
 * entity is written when the open succeeds. A step that fails undoes every
 * step before it, the last first, and the session is not opened: every entity
 * is left null, every callback dropped, the config consumed, and the answer is
 * the failed step's (z_open's, or the kind's declare door's). Before anything
 * is taken: Z_ERR_NULL for a NULL session, a NULL array of a count, a NULL
 * keyexpr or entity, or no callback for a subscriber or a queryable; Z_EINVAL
 * for a struct_size short of the struct or not the same in every element, a
 * kind no ZEXT_DECLARE_* names, or a callback given to a publisher or a token;
 * ZEXT_ERR_UNSUPPORTED for a kind this build does not declare, and on the
 * tokio engine. */
z_result_t zext_open_declared(z_owned_session_t *session,
                              z_moved_config_t *config,
                              const z_open_options_t *options,
                              zext_declaration_t *declarations, size_t count);

/* Undeclare the entities of the count elements of declarations, the last
 * first, each through its kind's undeclare door (its entity left null; a null
 * entity is passed over), then z_close the session. Every step is made; the
 * answer is the first step's that was not Z_OK. Z_ERR_NULL for a NULL session
 * or a NULL array of a count; Z_EINVAL for an array whose sizes
 * zext_open_declared refuses, nothing undeclared then. */
z_result_t zext_close_declared(z_loaned_session_t *session,
                               zext_declaration_t *declarations, size_t count);
#endif

#if defined(WZ_FEATURE_LINK_PEER) && WZ_FEATURE_LINK_PEER == 1
/* The node at the far end of the link a message came over, as the link's
 * handshake named it, written to out. Not the message's source: a message
 * routed to this node names the node that sent it (z_sample_source_info, a
 * reply's replier), and its link's peer is the node that forwarded it. A
 * clone of the message keeps it. Z_OK; Z_ERR_INVALID for a message of the
 * session's own, one the program made, one recovered from a cache, and one
 * whose link named no node (a multicast group's), out left as it was;
 * ZEXT_ERR_UNSUPPORTED where the engine names no link's peer (the tokio
 * engine); Z_ERR_NULL for a NULL message or out. */
z_result_t zext_sample_link_peer(const z_loaned_sample_t *sample, z_id_t *out);
#if defined(Z_FEATURE_QUERYABLE) && Z_FEATURE_QUERYABLE == 1
z_result_t zext_query_link_peer(const z_loaned_query_t *query, z_id_t *out);
#endif
#if defined(Z_FEATURE_QUERY) && Z_FEATURE_QUERY == 1
z_result_t zext_reply_link_peer(const z_loaned_reply_t *reply, z_id_t *out);
#endif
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
size_t zext_callbacks_refused(void);
#endif

/* ================================================ the program's transport
 *
 * A transport the program supplies: a program with a network stack of its
 * own (its TCP/IP and UDP) gives the session that stack in place of the
 * system's sockets. The session calls the program's open, send and close; the
 * program calls zext_transport_received, _event and _accepted when its stack
 * has something to say. Part of the unstable surface, and present only in a
 * build with the app-transport capability.
 *
 * WHAT IT CARRIES. A config given a transport (zext_config_transport) opens
 * every link of its session over it and none over the system's sockets:
 *   tcp/ connect   a stream the session dials        ZEXT_LINK_STREAM_DIAL
 *   tcp/ listen    a stream listener                 ZEXT_LINK_STREAM_LISTEN
 *   udp/ connect   a unicast datagram link           ZEXT_LINK_DATAGRAM
 *   udp/ listen    with #iface=, a multicast group   ZEXT_LINK_GROUP
 *   udp/ listen    without, a datagram listener      ZEXT_LINK_DATAGRAM_LISTEN
 * On a listener of either kind the program names each stream, or each
 * source that sends datagrams to it, with zext_transport_accepted, and
 * hands in what arrives on the link that returns.
 * Either engine of the library runs a session over it. z_open refuses a config
 * whose transport cannot carry what it names: another scheme (tls/, serial/,
 * ...), or a kind this build has no link of (a udp/ dial or a datagram
 * listener on the tokio engine without the udp link, a group in a build
 * without the multicast-transport capability, which a build that names
 * nothing has, the cooperative engine joining the group over the program's
 * transport as over the system's sockets), with
 * _Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN
 * (-92), as the same locator over the system's sockets is; a config with
 * neither connect nor listen (it would scout on the system's sockets) with
 * ZEXT_ERR_UNSUPPORTED (-3). A stream is framed by the session exactly as a
 * TCP socket is (the two-byte length before each batch), so the program
 * carries plain bytes. A datagram is one batch, taken whole or not at all: a
 * send answered with fewer bytes than it was given fails it. A group's
 * datagrams are handed in with the locator each came from
 * ("udp/<address>:<port>"), which tells the members apart; leaving the group
 * is the link's close.
 *
 * THE RECEIVE BOUND. A link queues at most APP_LINK_QUEUE_BYTES (a limit of
 * the build) of bytes the session has not read, in storage the link takes
 * when it is made, so nothing is allocated as bytes arrive. A call past the
 * bound, or past the storage the queued datagrams' locators also take, answers
 * ZEXT_ERR_LINK_FULL and takes nothing; once the session has read the queue
 * down to half, the transport calls the program's drained(context, link),
 * from a session thread, and the program hands the same bytes in again. A
 * program that gives no drained retries on its own. An empty queue takes any
 * call up to the bound. A call longer than the bound (or a datagram past
 * 65,535 bytes), or a locator longer than 254 bytes, is refused with
 * Z_EINVAL, as no queue of the link could take it: a stream's bytes are
 * handed in again in smaller calls.
 *
 * WHO OWNS WHAT. The program makes the transport (zext_transport_new) and
 * names it in every call it makes, so it can hand in bytes while z_open is
 * still running the handshake of a dial. A config given the transport holds
 * a reference, and so does a session opened from it, for as long as it has a
 * link; the program's own reference goes with zext_transport_drop. The
 * program's drop(context), when it is not NULL, runs once, after the last
 * call of open, send and close, when the last reference goes.
 *
 * HANDLES. The session names every link. open is handed the handle of the
 * link it opens, and the handle is valid before open is called, so the
 * program may report it connected, or hand in its first bytes, from its own
 * thread before open returns. A stream the program accepts on a listener is
 * named by zext_transport_accepted, which returns its handle. A handle is
 * never 0 and never reused while the transport lives. When the session lets a
 * link go it closes it on the program (close): until that close returns, a
 * call that names the link answers ZEXT_ERR_LINK_CLOSED; once it has
 * returned, the transport holds the handle no more and the call answers
 * ZEXT_ERR_LINK_UNKNOWN. A program whose receive runs on a thread of its own
 * can meet either while its close runs, and reads both as the end of the link.
 *
 * BUFFERS. The bytes of send are valid only during the call: the program
 * copies what it keeps. The bytes of zext_transport_received are copied
 * before it returns: the buffer is the program's again at once. Every string
 * either side passes is NUL-terminated and valid only during the call.
 *
 * WHAT THE PROGRAM'S ANSWERS DO.
 *   open  OK           the link is up now
 *         WOULD_BLOCK  under way: report CONNECTED, or CLOSED if it fails
 *                      (a session the library drives waits for the report
 *                      inside the open; one the application drives returns
 *                      and hears it at a step, see THE DRIVE OF A SESSION)
 *         CLOSED, FAILED, anything else
 *                      the open failed; the session reports it as a link that
 *                      did not open (a dial is retried on its schedule)
 *   send  OK, *written = n (0 < n <= len)
 *                      n bytes taken; the session sends the rest from n
 *         OK with *written = 0, or WOULD_BLOCK
 *                      nothing taken; the session sends nothing more on the
 *                      link until the program reports WRITABLE, then resumes
 *                      with the same bytes
 *         CLOSED       the link is closed; the session closes it as it closes
 *                      a socket the peer closed, and a dialled session dials
 *                      again on its reconnect schedule
 *         FAILED, anything else, or *written > len
 *                      the link has failed and is closed, as CLOSED
 * The program's events:
 *   CONNECTED          the link the session asked to open is up
 *   CLOSED             the link is gone (or its open failed); bytes already
 *                      handed in are still read, and every later call on it
 *                      is refused
 *   WRITABLE           a link whose send would block takes bytes again
 * A WRITABLE that arrives between a send's WOULD_BLOCK and the session hearing
 * it is not lost: that send is made again at once.
 *
 * THREADS. The session calls open, send, close and drained from its own
 * threads (on the cooperative engine, the thread that steps the session), one
 * call at a time per link, and never while it holds a lock of its own: a call
 * may call back into the transport (report CLOSED from inside close, hand
 * bytes to another link from inside send). The program's calls may come from
 * any thread, including from inside open, send and close: each takes the
 * transport's table for the length of one copy, never waits on the session,
 * and wakes the session's tasks after letting go of it. open, send and close
 * must not block for long: a send that cannot take the bytes now answers
 * WOULD_BLOCK.
 */

typedef uint64_t zext_link_t;

typedef uint8_t zext_link_kind_t;
#define ZEXT_LINK_STREAM_DIAL 0
#define ZEXT_LINK_STREAM_LISTEN 1
#define ZEXT_LINK_DATAGRAM 2
#define ZEXT_LINK_GROUP 3
#define ZEXT_LINK_DATAGRAM_LISTEN 4

typedef int8_t zext_link_result_t;
#define ZEXT_LINK_OK 0
#define ZEXT_LINK_WOULD_BLOCK 1
#define ZEXT_LINK_CLOSED 2
#define ZEXT_LINK_FAILED 3

typedef uint8_t zext_link_event_t;
#define ZEXT_LINK_EVENT_CONNECTED 0
#define ZEXT_LINK_EVENT_CLOSED 1
#define ZEXT_LINK_EVENT_WRITABLE 2

/* What the program's calls into the transport return beyond Z_OK, Z_ERR_NULL
 * and Z_EINVAL (-75). This library's own, as ZEXT_ERR_POLICY_OFF is. */
#define ZEXT_ERR_LINK_UNKNOWN (-4)  /* the transport holds no such link: it
                                         never gave the handle, or the session
                                         let the link go and the program's
                                         close of it returned */
#define ZEXT_ERR_LINK_NOT_OPEN (-5) /* not up yet: bytes or an accept before
                                         CONNECTED */
#define ZEXT_ERR_LINK_CLOSED (-6)   /* closing or closed, and still held:
                                         nothing taken */
#define ZEXT_ERR_LINK_KIND (-7)     /* not for this kind of link: bytes on a
                                         listener, an accept on a stream */
#define ZEXT_ERR_LINK_FULL (-8)     /* the link queues its bound: nothing
                                         taken, hand it in again after
                                         drained */

/* The calls the program supplies. open, send and close are required; drained
 * and drop may be NULL. struct_size is sizeof(zext_transport_t) as the
 * program's header declares it, and the table is read no further (THE SIZE
 * OF A TABLE, below). */
typedef struct zext_transport_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  void *context;
  zext_link_result_t (*open)(void *context, zext_link_t link,
                               zext_link_kind_t kind, const char *locator);
  zext_link_result_t (*send)(void *context, zext_link_t link,
                               const uint8_t *data, size_t len,
                               size_t *written);
  void (*close)(void *context, zext_link_t link);
  void (*drained)(void *context, zext_link_t link);
  void (*drop)(void *context);
} zext_transport_t;

typedef struct zext_owned_transport_t {
  void *_handle;
} zext_owned_transport_t;
typedef struct zext_loaned_transport_t {
  void *_handle;
} zext_loaned_transport_t;
typedef struct zext_moved_transport_t {
  zext_owned_transport_t _this;
} zext_moved_transport_t;

/* A transport over the calls in transport, which is copied. this_ holds the
 * null state on every error. Z_OK; Z_ERR_NULL for a NULL this_ or transport,
 * or a NULL open, send or close; Z_EINVAL for a struct_size short of the end
 * of close; ZEXT_ERR_UNSUPPORTED for a struct_size past this library's table
 * whose bytes past it are not all zero.
 *
 * THE SIZE OF A TABLE. A table of the program's calls (this one and
 * zext_time_base_t) is read no further than its struct_size; a call past it
 * is read as NULL, so a program built before an optional call was added
 * still hands a whole table. Its base, the struct_size every program gives at
 * least, ends after its last required call; a call added later is optional.
 * A table longer than the library's is taken when every byte past the
 * library's table is zero: a call the program sets and the library does not
 * have is refused rather than left uncalled. */
#if defined(WZ_FEATURE_APP_TRANSPORT) && WZ_FEATURE_APP_TRANSPORT == 1
z_result_t zext_transport_new(zext_owned_transport_t *this_,
                                const zext_transport_t *transport);

/* The session opened from config uses transport for every link its connect
 * and listen locators name; a second call replaces the first. The config
 * holds a reference of its own. Z_OK; Z_ERR_NULL for a NULL config, a NULL
 * transport or the null state. */
z_result_t zext_config_transport(z_loaned_config_t *config,
                                   const zext_loaned_transport_t *transport);

/* Bytes that arrived on link, copied before this returns; source is the
 * locator a datagram came from, or NULL (a group's datagrams need one). Z_OK;
 * Z_ERR_NULL for a NULL transport, NULL data with a length, or a group's
 * datagram with no source; Z_EINVAL for a source that is not UTF-8, or for
 * more than the link could ever hold at once (THE RECEIVE BOUND);
 * ZEXT_ERR_LINK_UNKNOWN, _NOT_OPEN, _CLOSED or _KIND; ZEXT_ERR_LINK_FULL
 * past the receive bound, nothing taken. */
z_result_t zext_transport_received(const zext_loaned_transport_t *transport,
                                     zext_link_t link, const uint8_t *data,
                                     size_t len, const char *source);

/* What happened to link: ZEXT_LINK_EVENT_CONNECTED, _CLOSED or _WRITABLE.
 * Z_OK; Z_ERR_NULL for a NULL transport; Z_EINVAL for another event;
 * ZEXT_ERR_LINK_UNKNOWN, or ZEXT_ERR_LINK_CLOSED for a link already
 * closed. */
z_result_t zext_transport_event(const zext_loaned_transport_t *transport,
                                  zext_link_t link,
                                  zext_link_event_t event);
#endif /* WZ_FEATURE_APP_TRANSPORT */

/* Why a link went: a kind, and the stack's own number for it (errno, a
 * Winsock code, the program's own), 0 for none. Both engines read a socket's
 * failure into a kind through one table; the number is kept as the stack gave
 * it. Sized by the program as every zext struct is: struct_size first,
 * sizeof(zext_link_cause_t) when written. */
typedef struct zext_link_cause_t {
  size_t struct_size;
  uint8_t kind;        /* a ZEXT_LINK_CAUSE_* */
  uint8_t reserved[3]; /* zero */
  int32_t native;
} zext_link_cause_t;
#define ZEXT_LINK_CAUSE_UNSTATED 0       /* no cause told */
#define ZEXT_LINK_CAUSE_REFUSED 1        /* the far end refused it */
#define ZEXT_LINK_CAUSE_RESET 2          /* reset or aborted */
#define ZEXT_LINK_CAUSE_TIMEOUT 3        /* timed out */
#define ZEXT_LINK_CAUSE_UNREACHABLE 4    /* no route to the network or host */
#define ZEXT_LINK_CAUSE_CLOSED_BY_PEER 5 /* the peer ended it in order */
#define ZEXT_LINK_CAUSE_OTHER 255        /* another failure: see native */

/* link failed, for cause (read no further than its struct_size): the link is
 * closed as zext_transport_event(.., ZEXT_LINK_EVENT_CLOSED) closes it, the
 * bytes the session has not read still read first, and the session tells
 * cause of the link's end (zext_link_event_cause). A link closed with
 * ZEXT_LINK_EVENT_CLOSED alone ends as closed by its peer. Z_OK; Z_ERR_NULL
 * for a NULL transport or cause; Z_EINVAL for a struct_size short of the
 * struct or a kind no ZEXT_LINK_CAUSE_* names; ZEXT_ERR_UNSUPPORTED for a
 * longer struct with a byte set past this library's; ZEXT_ERR_LINK_UNKNOWN,
 * or ZEXT_ERR_LINK_CLOSED for a link already closed, its cause not taken. */
#if defined(WZ_FEATURE_APP_TRANSPORT) && WZ_FEATURE_APP_TRANSPORT == 1
z_result_t zext_transport_failed(const zext_loaned_transport_t *transport,
                                   zext_link_t link,
                                   const zext_link_cause_t *cause);

/* A stream the program accepted on listener, whose remote end it names remote
 * (a locator such as "tcp/<address>:<port>"); out_link receives the new
 * link's handle, and 0 on every error. Z_OK; Z_ERR_NULL for a NULL transport,
 * remote or out_link; Z_EINVAL for a remote that is not UTF-8;
 * ZEXT_ERR_LINK_UNKNOWN, _NOT_OPEN (not listening yet), _CLOSED or _KIND
 * (not a listener). */
z_result_t zext_transport_accepted(const zext_loaned_transport_t *transport,
                                     zext_link_t listener, const char *remote,
                                     zext_link_t *out_link);

const zext_loaned_transport_t *zext_transport_loan(
    const zext_owned_transport_t *this_);
zext_moved_transport_t *zext_transport_move(
    zext_owned_transport_t *this_);
void zext_transport_drop(zext_moved_transport_t *this_);
void zext_internal_transport_null(zext_owned_transport_t *this_);
bool zext_internal_transport_check(const zext_owned_transport_t *this_);
#endif /* WZ_FEATURE_APP_TRANSPORT */

/* The local binding of a group link, read for the program's stack. The
 * program's open of a ZEXT_LINK_GROUP is handed the group's locator, whose
 * keys state where the link binds (bind=, the sending side's address) and on
 * which interface it joins (iface=, the receiving side's, by name or by an
 * address). zext_group_binding reads them with the session's own reader of a
 * group endpoint, the one it joins a group on the system's sockets by, so the
 * program's stack binds the link as the sockets would. Nothing is stored and
 * nothing allocated. */
#define ZEXT_LINK_ADDRESS_NONE 0
#define ZEXT_LINK_ADDRESS_IPV4 4
#define ZEXT_LINK_ADDRESS_IPV6 6

typedef struct zext_link_address_t {
  uint8_t family;      /* ZEXT_LINK_ADDRESS_* */
  uint8_t reserved;    /* zero */
  uint16_t port;       /* host order; 0 where none is stated */
  uint32_t scope_id;   /* the IPv6 scope, 0 otherwise */
  uint8_t address[16]; /* network order; an IPv4 address in the first four */
} zext_link_address_t;

typedef struct zext_group_binding_t {
  size_t struct_size;          /* sizeof, set by the program; set to the bytes written */
  zext_link_address_t group;   /* the group's address and port */
  zext_link_address_t send;    /* bind=: the sending side's address; NONE if absent */
  zext_link_address_t receive; /* iface= naming an address, port 0; NONE otherwise */
  const char *iface;           /* iface= as written, into locator; NULL if absent */
  size_t iface_len;            /* its bytes, no terminator; 0 if absent */
} zext_group_binding_t;

/* Read the binding of the group locator names into out, no further than its
 * struct_size; iface points into locator and is valid as long as it is.
 * Z_OK; Z_ERR_NULL for a NULL locator or out; Z_EINVAL for a struct_size
 * under the struct, nothing written; Z_ERR_INVALID for a locator that is not
 * UTF-8 or names no group a session joins; ZEXT_ERR_UNSUPPORTED for a key the
 * build does not read (bind= without the multicast-locator-keys capability)
 * and for a group of a kind other than UDP. Nothing is written on a refusal. */
#if defined(WZ_FEATURE_APP_TRANSPORT) && WZ_FEATURE_APP_TRANSPORT == 1
z_result_t zext_group_binding(const char *locator, zext_group_binding_t *out);
#endif

/* ================================================ why a link went
 *
 * zenoh-pico's link event has no room for a cause, and pico's link events
 * listener is handed pico's event as it is. This library's listener
 * (zext_declare_link_events_listener) is handed a link event of its own:
 * pico's event, which the value owns, and why its link left beside it, the
 * cause the session was told (zext_link_cause_t), as the program's transport
 * stated it (zext_transport_failed) or as the engine read it from its
 * socket's failure. A PUT, and a link whose session was told no cause, carry
 * ZEXT_LINK_CAUSE_UNSTATED.
 *
 * The event a callback is handed is lent for the call: read pico's event
 * through z_link_event_loan(&event->event), and keep it past the call with
 * zext_link_event_with_cause_clone, whose copy the program drops with
 * zext_link_event_with_cause_drop. Every struct here is sized by the program,
 * struct_size first. The listener's options, places
 * (MAX_LINK_EVENTS_LISTENERS), order of events and undeclaration
 * (z_undeclare_link_events_listener) are pico's link listener's. Present in a
 * build with the link-event-cause capability (WZ_FEATURE_LINK_EVENT_CAUSE of
 * the config.h of the library's build). */
#if defined(Z_FEATURE_CONNECTIVITY) && Z_FEATURE_CONNECTIVITY == 1 && \
    defined(WZ_FEATURE_LINK_EVENT_CAUSE) && WZ_FEATURE_LINK_EVENT_CAUSE == 1
typedef struct zext_link_event_with_cause_t {
  size_t struct_size;
  z_owned_link_event_t event; /* pico's event, owned by this value */
  zext_link_cause_t cause;    /* why the link left */
} zext_link_event_with_cause_t;

typedef struct zext_link_event_with_cause_callback_t {
  size_t struct_size;
  void (*call)(const zext_link_event_with_cause_t *event, void *context);
  void (*drop)(void *context); /* once, after the last call; may be NULL */
  void *context;
} zext_link_event_with_cause_callback_t;

/* Declare the listener above on session, its handle in listener, undeclared
 * with z_undeclare_link_events_listener; callback read no further than its
 * struct_size; options as z_declare_link_events_listener's, NULL for none.
 * Z_OK; Z_ERR_NULL for a NULL listener or callback; Z_EINVAL for a
 * struct_size short of the struct or an options transport that holds
 * nothing; ZEXT_ERR_UNSUPPORTED for a longer struct with a byte set past this
 * library's; _Z_ERR_SESSION_CLOSED for a NULL or closed session: on each of
 * these the context stays the program's and drop does not run.
 * _Z_ERR_SYSTEM_OUT_OF_MEMORY when every place is held, drop run then. */
z_result_t zext_declare_link_events_listener(
    const z_loaned_session_t *session, z_owned_link_events_listener_t *listener,
    const zext_link_event_with_cause_callback_t *callback,
    z_link_events_listener_options_t *options);

/* Why the link of event left, written to out no further than its
 * struct_size. Z_OK; Z_ERR_NULL for a NULL event or out; Z_EINVAL for a
 * struct_size of either short of its struct, nothing written. */
z_result_t zext_link_event_cause(const zext_link_event_with_cause_t *event,
                                   zext_link_cause_t *out);

/* src copied into dst: pico's event cloned with z_link_event_clone and the
 * cause with it; dst's struct_size kept, what it held not released. Z_OK;
 * Z_ERR_NULL for a NULL dst or src; Z_EINVAL for a struct_size of either
 * short of the struct, nothing written. */
z_result_t zext_link_event_with_cause_clone(zext_link_event_with_cause_t *dst,
                                   const zext_link_event_with_cause_t *src);

/* Release what a clone holds: pico's event dropped, the cause left unstated.
 * NULL, and a struct_size short of the struct, are left alone. Not for the
 * event a callback is lent, which the library releases. */
void zext_link_event_with_cause_drop(zext_link_event_with_cause_t *event);
#endif

/* ================================================ what a session says of each link
 *
 * Which end opened each link of a session, and whether the two ends have
 * told each other the declarations they held when it came up: both its own
 * replay has sent its last turn, and, where the two meet as two peers that end
 * their declarations with the DeclareFinal of the initial interest, the peer's
 * Final has arrived (any other pair, the session's side alone). A declaration
 * made after does not withdraw it. Each is read as it stands when it is asked;
 * nothing is sent and nothing waits. Every struct here is sized by the
 * program, struct_size first. Present in a build with the link-facts
 * capability (WZ_FEATURE_LINK_FACTS of the config.h of the library's build). */
#if defined(Z_FEATURE_CONNECTIVITY) && Z_FEATURE_CONNECTIVITY == 1 && \
    defined(WZ_FEATURE_LINK_FACTS) && WZ_FEATURE_LINK_FACTS == 1
#define ZEXT_LINK_ROLE_UNSTATED 0 /* the engine cannot say */
#define ZEXT_LINK_ROLE_DIALLED 1  /* this session dialled it */
#define ZEXT_LINK_ROLE_ACCEPTED 2 /* the peer dialled it, on a port the
                                     session listens on */
#define ZEXT_LINK_ROLE_GROUP 3    /* a member of a multicast group the session
                                     joined */
/* lost_frames of a link whose count the session could not read: a group's
 * member, whose frames the group's link sends. */
#define ZEXT_LINK_LOST_FRAMES_UNREAD UINT64_MAX

/* Sized by the program: a program compiled before lost_frames sized it to
 * end at reserved, and the door writes no further than its struct_size. */
typedef struct zext_link_facts_t {
  size_t struct_size;
  uint8_t role;                /* ZEXT_LINK_ROLE_* */
  uint8_t declarations_synced; /* 1 once both ends told each other */
  uint8_t reserved[6];         /* zero */
  uint64_t lost_frames; /* frames handed to the link that it did not write */
} zext_link_facts_t;

/* What session says of link, a link z_info_links or a link event handed the
 * program (or a clone of one), found among the session's links by its peer
 * and its two ends, written to out no further than its struct_size. Z_OK;
 * Z_ERR_NULL for a NULL session, link or out; Z_EINVAL for a struct_size short
 * of the struct; _Z_ERR_SESSION_CLOSED for a closed session;
 * ZEXT_ERR_LINK_UNKNOWN when no link of the session is link (it went since,
 * or its ends were taken out of the value). out is written only with Z_OK. */
z_result_t zext_link_facts(const z_loaned_session_t *session,
                           const z_loaned_link_t *link, zext_link_facts_t *out);

/* Sized as zext_link_facts_t is: the base ends at accepted_synced. */
typedef struct zext_session_links_t {
  size_t struct_size;
  size_t dialled;         /* unicast links up that the session dialled */
  size_t accepted;        /* unicast links up that it accepted */
  size_t dialled_synced;  /* of dialled, those whose declarations are synced */
  size_t accepted_synced; /* of accepted, those whose declarations are synced */
  uint64_t lost_frames;   /* summed over the counted links, saturating */
} zext_session_links_t;

/* The session's unicast links that are up, counted by the end that opened
 * each and by whether its declarations are synced, in one walk of the links
 * and no callback; a group's members are counted in none. Written to out no
 * further than its struct_size. Z_OK; Z_ERR_NULL for a NULL session or out;
 * Z_EINVAL for a struct_size short of the struct; _Z_ERR_SESSION_CLOSED for a
 * closed session. out is written only with Z_OK. */
z_result_t zext_session_links(const z_loaned_session_t *session,
                              zext_session_links_t *out);
#endif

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

/* The calls the program supplies. now_ns is required; drop may be NULL.
 * struct_size is sizeof(zext_time_base_t) as the program's header declares
 * it (THE SIZE OF A TABLE, at zext_transport_new). */
typedef struct zext_time_base_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  void *context;
  uint64_t (*now_ns)(void *context);
  void (*drop)(void *context);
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

/* A time base over the calls in time_base, which are copied. this_ holds the
 * null state on every error. Z_OK; Z_ERR_NULL for a NULL this_ or time_base,
 * or a NULL now_ns; Z_EINVAL for a struct_size short of the end of now_ns;
 * ZEXT_ERR_UNSUPPORTED for a struct_size past this library's table whose
 * bytes past it are not all zero. */
#if defined(WZ_FEATURE_TIME_BASE) && WZ_FEATURE_TIME_BASE == 1
z_result_t zext_time_base_new(zext_owned_time_base_t *this_,
                                const zext_time_base_t *time_base);

/* The session opened from config times its deadlines by time_base; a second
 * call replaces the first. The config holds a reference of its own. Z_OK;
 * Z_ERR_NULL for a NULL config, a NULL time base or the null state. */
z_result_t zext_config_time_base(z_loaned_config_t *config,
                                   const zext_loaned_time_base_t *time_base);

/* The program's time has moved on: every wait of a session on time_base whose
 * time has come by the program's reading now ends. Z_OK; Z_ERR_NULL for a
 * NULL time base or the null state. */
z_result_t zext_time_base_advanced(
    const zext_loaned_time_base_t *time_base);

const zext_loaned_time_base_t *zext_time_base_loan(
    const zext_owned_time_base_t *this_);
zext_moved_time_base_t *zext_time_base_move(
    zext_owned_time_base_t *this_);
void zext_time_base_drop(zext_moved_time_base_t *this_);
void zext_internal_time_base_null(zext_owned_time_base_t *this_);
bool zext_internal_time_base_check(const zext_owned_time_base_t *this_);
#endif /* WZ_FEATURE_TIME_BASE */

/* ================================================ fixed pools for the library's objects
 *
 * The objects a program holds that no session holds for it: the object behind
 * each owned handle of a session, a publisher, a subscriber, a queryable, a
 * liveliness token or subscriber, behind an owned sample, reply, reply error,
 * query or payload, and the configs and kept hellos (z_hello_clone) a
 * program makes before any session. They are taken from fixed pools reserved
 * once, in place of the heap, so that the program makes no allocation for
 * them while it runs. A library without the tokio engine has the pools in
 * every build, reserved by its first object from the build's limits; these
 * doors, which let a program reserve them with counts of its own and read
 * what they hold, are part of the unstable surface and present only in a
 * build with the object-pool capability; zext_object_pool_place also needs
 * object-pool-region.
 *
 * THE POOLS. One per kind of object, of as many slots as its count, each
 * slot the object's own size rounded up to 16 bytes. The pool of one kind
 * never lends a slot to another, so each kind holds what was stated for it
 * and no more. zext_object_pool_class reports the pools by size class, of
 * ZEXT_OBJECT_POOL_CLASSES classes whose largest slots are 16 bytes, then
 * each twice the one before: the pools whose slots a class holds together,
 * the kinds' and the payload blocks', with the bytes their slots take. A pool
 * of slots larger than the largest class is reported by none.
 *
 * THE PAYLOAD BLOCKS. The bytes the owned payloads, strings and slices carry
 * lie beside the pools, in three pools of fixed blocks: small_payload_blocks
 * blocks of PAYLOAD_SMALL_BLOCK_BYTES, medium_payload_blocks blocks of
 * PAYLOAD_MEDIUM_BLOCK_BYTES, and large_payload_blocks blocks that each hold
 * the largest message a session of the build delivers (the larger of
 * PICO_FRAG_MAX_BYTES and the batch sizes), each block's bytes counting a
 * 16-byte head. A payload takes a block of the smallest pool whose blocks
 * hold it and that has one free. One no free block holds is refused, and
 * counted in the class of the smallest pool whose blocks hold it, or of its
 * own bytes when none does. payload_bytes is refused with Z_EINVAL when it is
 * not 0: bytes are no count of blocks of each size.
 *
 * THE COUNTS. The program states how many of each object it holds at once.
 * The entity counts (queriers, keyexprs, gets, liveliness_gets, decl_watches,
 * transport_events_listeners and link_events_listeners) are per session and
 * are multiplied by sessions; the rest are for all sessions together. A
 * publisher, a subscriber, a queryable, a liveliness token, a liveliness
 * subscriber and a matching listener take no slot: the handle of one is its
 * engine and its row in its session's table (a publisher's, its write
 * filter's), which MAX_PUBLISHERS, MAX_SUBSCRIPTIONS, MAX_QUERYABLES,
 * MAX_LOCAL_TOKENS, MAX_LIVELINESS_SUBSCRIPTIONS and MAX_MATCHING_LISTENERS
 * bound, so their counts are accepted with any value and have no effect. A
 * session's queriers, declared key expressions, pending gets and liveliness
 * gets, declaration watches and transport and link events listeners are
 * bounded by the limits it opens under (MAX_QUERIERS, MAX_DECLARED_KEYEXPRS,
 * MAX_PENDING_QUERIES, MAX_PENDING_LIVELINESS_GETS, MAX_DECL_WATCHES,
 * MAX_TRANSPORT_EVENTS_LISTENERS, MAX_LINK_EVENTS_LISTENERS): a count of
 * one of those left 0 takes its limit's bound, a count above the bound is
 * held to it, and a count left 0 whose limit holds no bound is refused. The
 * other counts are as stated, 0 being none, so a program that reserves its
 * own pools states the configs it opens from and the payload blocks its
 * payloads take. A count of an object the build has none of is not read.
 *
 * THE SIZE. The counts are a sized struct (SIZED STRUCTS, at the top): a
 * program compiled before a count was added states it as 0, its limit's
 * bound, and a struct_size short of the end of encodings, the counts every
 * program states, is refused with Z_EINVAL by every door that reads counts,
 * which then sizes and reserves nothing.
 *
 * RESERVING. With nothing reserved, the first object the program makes
 * reserves the build's pools: HELD_SESSIONS sessions, each with the entities
 * its limits admit, HELD_SAMPLES, HELD_REPLIES, HELD_QUERIES and
 * HELD_ENCODINGS of the owned values, HELD_CONFIGS configs, HELD_HELLOS
 * kept hellos, and HELD_SMALL_PAYLOAD_BLOCKS, HELD_MEDIUM_PAYLOAD_BLOCKS and
 * HELD_LARGE_PAYLOAD_BLOCKS payload blocks. A program that states counts of
 * its own reserves them before its first object instead.
 *
 * RUNNING. Nothing falls back to the heap. A pool with no free slot, or a
 * build's reservation the heap cannot give, refuses the object: the call that
 * wanted it answers _Z_ERR_SYSTEM_OUT_OF_MEMORY having made, opened, declared
 * or held nothing (z_config_default, z_config_clone, z_hello_clone, z_open,
 * z_declare_querier, z_declare_keyexpr, the clone and
 * take_from_loaned of a sample, reply, reply error or query, and the
 * constructors and copies of a payload, a string, a slice or an encoding,
 * which leave it null; an encoding whose schema is longer than
 * MAX_ENCODING_SCHEMA_BYTES is refused the same way). An object let go frees
 * its slot. Key expressions not declared, the handles of strings, slices and
 * string arrays, closures and the handles of the other zext doors are the
 * heap's in either build. */
#define ZEXT_OBJECT_POOL_CLASSES 11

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
                 * a payload block for its bytes */
  size_t configs;
  size_t hellos;
  size_t payload_bytes; /* 0; any other value is refused with Z_EINVAL */
  size_t queriers;
  size_t keyexprs;
  size_t encodings;
  /* Read only when struct_size holds them, 0 otherwise (THE SIZE). */
  size_t gets;
  size_t liveliness_gets;
  size_t matching_listeners; /* as subscribers */
  size_t decl_watches;
  size_t transport_events_listeners;
  size_t link_events_listeners;
  size_t small_payload_blocks;
  size_t medium_payload_blocks;
  size_t large_payload_blocks;
} zext_object_pool_counts_t;

typedef struct zext_object_pool_class_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  size_t slot_bytes;
  size_t slots;
  size_t in_use;
  size_t high_water;
  size_t refused;
  size_t bytes;
} zext_object_pool_class_t;

/* The bytes the pools of counts take, in out_bytes (0 on every error): the
 * memory zext_object_pool_place needs. Z_OK; _Z_ERR_NULL for a NULL
 * argument; _Z_ERR_CONFIG_INVALID_VALUE for counts that make no pool (a
 * count left 0 whose limit holds no bound, or no slot at all);
 * _Z_ERR_SYSTEM_OUT_OF_MEMORY for more than the address space holds;
 * Z_EINVAL for a struct_size short of the base (THE SIZE) or a payload_bytes
 * not 0. */
#if defined(WZ_FEATURE_OBJECT_POOL) && WZ_FEATURE_OBJECT_POOL == 1
z_result_t zext_object_pool_bytes(const zext_object_pool_counts_t *counts,
                                    size_t *out_bytes);

/* Reserve the pools of counts from the heap, in one allocation. Z_OK;
 * _Z_ERR_NULL for a NULL counts; _Z_ERR_CONFIG_INVALID_VALUE for counts that
 * make no pool; _Z_ERR_SYSTEM_OUT_OF_MEMORY when the heap has not the
 * memory; Z_EINVAL when pools are reserved already, for a struct_size short
 * of the base (THE SIZE), or for a payload_bytes not 0. A refusal leaves the
 * heap as it was. */
z_result_t zext_object_pool_reserve(const zext_object_pool_counts_t *counts);

/* Reserve the pools of counts over the len bytes at base, which the program
 * hands over until zext_object_pool_release and must not touch meanwhile.
 * Z_OK; _Z_ERR_NULL for a NULL argument; _Z_ERR_CONFIG_INVALID_VALUE for
 * counts that make no pool; Z_EINVAL for a base not aligned to 16 bytes,
 * when pools are reserved already, for a struct_size short of the base
 * (THE SIZE) or a payload_bytes not 0; _Z_ERR_SYSTEM_OUT_OF_MEMORY for a len
 * under what zext_object_pool_bytes answers. A refused call writes nothing
 * at base. */
#if defined(WZ_FEATURE_OBJECT_POOL_REGION) && WZ_FEATURE_OBJECT_POOL_REGION == 1
z_result_t zext_object_pool_place(void *base, size_t len,
                                    const zext_object_pool_counts_t *counts);
#endif

/* The pools of size class (0 to ZEXT_OBJECT_POOL_CLASSES - 1) together, in
 * out: the class's largest slot (slot_bytes; each slot of an object is the
 * object's own size, rounded up to 16 bytes, so the slots of one class
 * differ), and while pools are reserved their slots, the bytes those take
 * (bytes), those in use, the most in use at once and the objects they
 * refused. Z_OK; _Z_ERR_NULL for a NULL out; Z_EINVAL for a class past the
 * last. */
z_result_t zext_object_pool_class(size_t class_index,
                                    zext_object_pool_class_t *out);

/* Give the pools up: the heap's memory is freed and the program's is the
 * program's again; the next object reserves the build's pools again. Z_OK,
 * also when none are reserved; Z_EINVAL while an object is held in them,
 * which keeps them. */
z_result_t zext_object_pool_release(void);
#endif /* WZ_FEATURE_OBJECT_POOL */

/* ================================================ channels in the program's memory
 *
 * Channels for samples, queries and replies whose every part lies in memory
 * the program hands over: zenoh-pico's channels (z_fifo_channel_*_new,
 * z_ring_channel_*_new) take their cell, their counter, their places and a
 * cell per element from the heap, a full fifo waits for the program or drops
 * unseen, and their receive waits with no bound or not at all. Present only in
 * a build with the placed-channels capability.
 *
 * THE STORAGE. zext_channel_K_bytes answers the bytes a channel of options
 * takes (its state and capacity places of sizeof(z_owned_K_t)), and
 * zext_channel_K_place lays the channel out over the program's storage of len
 * bytes, aligned to 16, writing callback, a closure of the kind, and channel,
 * the handle. Ask the bytes at run time: the state is the library's, and a
 * later library may lay it out otherwise. The storage is the library's until
 * both the handle and the callback have been dropped;
 * zext_channel_storage_held answers whether it still is.
 *
 * THE CALLBACK goes to any door that takes a closure of its kind (a
 * subscriber, a liveliness or advanced subscriber, a queryable, z_get,
 * z_querier_get, z_liveliness_get) or is dropped. Each call keeps a copy of
 * the element it is lent, as z_K_take_from_loaned does, in the next free
 * place; it never waits and calls no code of the program. With every place
 * held, ZEXT_CHANNEL_FULL_REFUSE refuses the newest without copying it and
 * ZEXT_CHANNEL_FULL_DROP_OLDEST drops the oldest held; a copy refused for want
 * of room (on the cooperative engine, a full object pool or payload block)
 * leaves the channel as it was. Each is counted (zext_channel_counts_t). Its
 * drop closes the channel; once the handle is dropped it keeps nothing.
 *
 * THE RECEIVES null out, then move the oldest element into it: Z_OK. With
 * nothing held, try_recv answers Z_CHANNEL_NODATA at once; recv waits for an
 * element or the close until deadline, an absolute reading of the clock
 * z_clock_now reads, and answers Z_CHANNEL_NODATA once it has passed (to the
 * microsecond); a NULL deadline waits with no bound. An element held when the
 * call begins is taken even past the deadline. A closed channel with nothing
 * held answers Z_CHANNEL_DISCONNECTED. Z_ERR_NULL for a NULL channel or out,
 * or a channel in its null state. recv is in the multi-threaded arm only: in
 * the single-threaded one nothing puts an element in while the program waits.
 * A wait on the thread that would deliver (a session's drive thread, a
 * callback) is answered only by its deadline or another thread's put.
 *
 * NO HEAP. place, the callback but for its copy, the receives, counts and drop
 * allocate nothing, on either engine. */
#if defined(WZ_FEATURE_PLACED_CHANNELS) && WZ_FEATURE_PLACED_CHANNELS == 1
typedef uint8_t zext_channel_full_t;
#define ZEXT_CHANNEL_FULL_REFUSE 0      /* the newest refused, the held kept */
#define ZEXT_CHANNEL_FULL_DROP_OLDEST 1 /* the oldest held dropped for it */

/* Read under SIZED STRUCTS, and written by zext_channel_options_default:
 * zero it and set struct_size before asking for the defaults. */
typedef struct zext_channel_options_t {
  size_t struct_size;       /* sizeof this struct, set by the program */
  size_t capacity;          /* elements held at once, at least 1; 256 */
  zext_channel_full_t full; /* ZEXT_CHANNEL_FULL_REFUSE */
} zext_channel_options_t;

typedef struct zext_channel_counts_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  size_t capacity;
  size_t held;        /* elements held now */
  size_t most_held;   /* the most held at once */
  uint64_t taken;     /* elements the callback put in */
  uint64_t refused;   /* refused for want of a free place */
  uint64_t dropped;   /* held ones dropped for a newer */
  uint64_t not_kept;  /* lost because their copy found no room */
  bool closed;        /* the callback has been dropped */
} zext_channel_counts_t;

void zext_channel_options_default(zext_channel_options_t *options);

/* Whether the channel placed in storage is still held by its handle or its
 * callback; false for NULL. Only for storage a channel was placed in. */
bool zext_channel_storage_held(const void *storage);

/* The doors of the channels of each element kind, as the section states:
 *
 * bytes: Z_OK; Z_ERR_NULL for a NULL options or out_bytes; Z_EINVAL for a
 * capacity of 0, a full this library does not have, or a struct_size short of
 * the struct; ZEXT_ERR_UNSUPPORTED for a longer struct with a member set this
 * library does not have; _Z_ERR_SYSTEM_OUT_OF_MEMORY for a size past what an
 * object may take. out_bytes is 0 on each error.
 *
 * place: the answers of bytes, and Z_ERR_NULL for a NULL storage, callback or
 * channel; Z_EINVAL for storage not aligned to 16;
 * _Z_ERR_SYSTEM_OUT_OF_MEMORY for a len under the bytes. A refused place
 * writes nothing at storage and leaves callback and channel null.
 *
 * counts: Z_OK; Z_ERR_NULL for a NULL channel or out, or the null state;
 * Z_EINVAL for a struct_size short of the struct, out then as it was.
 *
 * drop nulls the handle and drops the elements still held. */
typedef struct zext_owned_channel_sample_t {
  void *_channel;
} zext_owned_channel_sample_t;
typedef struct zext_loaned_channel_sample_t {
  void *_channel;
} zext_loaned_channel_sample_t;
typedef struct zext_moved_channel_sample_t {
  zext_owned_channel_sample_t _this;
} zext_moved_channel_sample_t;

z_result_t zext_channel_sample_bytes(const zext_channel_options_t *options,
                                   size_t *out_bytes);
z_result_t zext_channel_sample_place(void *storage, size_t len,
                                   const zext_channel_options_t *options,
                                   z_owned_closure_sample_t *callback,
                                   zext_owned_channel_sample_t *channel);
z_result_t zext_channel_sample_try_recv(
    const zext_loaned_channel_sample_t *channel, z_owned_sample_t *out);
#if defined(Z_FEATURE_MULTI_THREAD) && Z_FEATURE_MULTI_THREAD == 1
z_result_t zext_channel_sample_recv(const zext_loaned_channel_sample_t *channel,
                                  z_owned_sample_t *out,
                                  const z_clock_t *deadline);
#endif
z_result_t zext_channel_sample_counts(
    const zext_loaned_channel_sample_t *channel, zext_channel_counts_t *out);
const zext_loaned_channel_sample_t *zext_channel_sample_loan(
    const zext_owned_channel_sample_t *channel);
zext_moved_channel_sample_t *zext_channel_sample_move(
    zext_owned_channel_sample_t *channel);
void zext_channel_sample_drop(zext_moved_channel_sample_t *channel);
void zext_internal_channel_sample_null(zext_owned_channel_sample_t *channel);
bool zext_internal_channel_sample_check(
    const zext_owned_channel_sample_t *channel);

#if defined(Z_FEATURE_QUERYABLE) && Z_FEATURE_QUERYABLE == 1
typedef struct zext_owned_channel_query_t {
  void *_channel;
} zext_owned_channel_query_t;
typedef struct zext_loaned_channel_query_t {
  void *_channel;
} zext_loaned_channel_query_t;
typedef struct zext_moved_channel_query_t {
  zext_owned_channel_query_t _this;
} zext_moved_channel_query_t;

z_result_t zext_channel_query_bytes(const zext_channel_options_t *options,
                                   size_t *out_bytes);
z_result_t zext_channel_query_place(void *storage, size_t len,
                                   const zext_channel_options_t *options,
                                   z_owned_closure_query_t *callback,
                                   zext_owned_channel_query_t *channel);
z_result_t zext_channel_query_try_recv(
    const zext_loaned_channel_query_t *channel, z_owned_query_t *out);
#if defined(Z_FEATURE_MULTI_THREAD) && Z_FEATURE_MULTI_THREAD == 1
z_result_t zext_channel_query_recv(const zext_loaned_channel_query_t *channel,
                                  z_owned_query_t *out,
                                  const z_clock_t *deadline);
#endif
z_result_t zext_channel_query_counts(
    const zext_loaned_channel_query_t *channel, zext_channel_counts_t *out);
const zext_loaned_channel_query_t *zext_channel_query_loan(
    const zext_owned_channel_query_t *channel);
zext_moved_channel_query_t *zext_channel_query_move(
    zext_owned_channel_query_t *channel);
void zext_channel_query_drop(zext_moved_channel_query_t *channel);
void zext_internal_channel_query_null(zext_owned_channel_query_t *channel);
bool zext_internal_channel_query_check(
    const zext_owned_channel_query_t *channel);
#endif

#if defined(Z_FEATURE_QUERY) && Z_FEATURE_QUERY == 1
typedef struct zext_owned_channel_reply_t {
  void *_channel;
} zext_owned_channel_reply_t;
typedef struct zext_loaned_channel_reply_t {
  void *_channel;
} zext_loaned_channel_reply_t;
typedef struct zext_moved_channel_reply_t {
  zext_owned_channel_reply_t _this;
} zext_moved_channel_reply_t;

z_result_t zext_channel_reply_bytes(const zext_channel_options_t *options,
                                   size_t *out_bytes);
z_result_t zext_channel_reply_place(void *storage, size_t len,
                                   const zext_channel_options_t *options,
                                   z_owned_closure_reply_t *callback,
                                   zext_owned_channel_reply_t *channel);
z_result_t zext_channel_reply_try_recv(
    const zext_loaned_channel_reply_t *channel, z_owned_reply_t *out);
#if defined(Z_FEATURE_MULTI_THREAD) && Z_FEATURE_MULTI_THREAD == 1
z_result_t zext_channel_reply_recv(const zext_loaned_channel_reply_t *channel,
                                  z_owned_reply_t *out,
                                  const z_clock_t *deadline);
#endif
z_result_t zext_channel_reply_counts(
    const zext_loaned_channel_reply_t *channel, zext_channel_counts_t *out);
const zext_loaned_channel_reply_t *zext_channel_reply_loan(
    const zext_owned_channel_reply_t *channel);
zext_moved_channel_reply_t *zext_channel_reply_move(
    zext_owned_channel_reply_t *channel);
void zext_channel_reply_drop(zext_moved_channel_reply_t *channel);
void zext_internal_channel_reply_null(zext_owned_channel_reply_t *channel);
bool zext_internal_channel_reply_check(
    const zext_owned_channel_reply_t *channel);
#endif
#endif /* WZ_FEATURE_PLACED_CHANNELS */

/* The numbers zext_object_pool_kind reports one pool by: each kind of object
 * the program holds keeps its number in every build (a number between them is
 * a kind whose objects take no slot), and after the kinds come the pools of
 * payload blocks, small, middle and largest. */
#define ZEXT_OBJECT_POOL_KIND_SESSION 0
#define ZEXT_OBJECT_POOL_KIND_SAMPLE 6
#define ZEXT_OBJECT_POOL_KIND_REPLY 7
#define ZEXT_OBJECT_POOL_KIND_QUERY 8
#define ZEXT_OBJECT_POOL_KIND_CONFIG 10
#define ZEXT_OBJECT_POOL_KIND_HELLO 11
#define ZEXT_OBJECT_POOL_KIND_QUERIER 12
#define ZEXT_OBJECT_POOL_KIND_KEYEXPR 13
#define ZEXT_OBJECT_POOL_KIND_ENCODING 14
#define ZEXT_OBJECT_POOL_KIND_GET 15
#define ZEXT_OBJECT_POOL_KIND_LIVELINESS_GET 16
#define ZEXT_OBJECT_POOL_KIND_DECL_WATCH 18
#define ZEXT_OBJECT_POOL_KIND_TRANSPORT_EVENTS_LISTENER 19
#define ZEXT_OBJECT_POOL_KIND_ADVANCED_PUBLISHER 20
#define ZEXT_OBJECT_POOL_KIND_ADVANCED_SUBSCRIBER 21
#define ZEXT_OBJECT_POOL_KIND_LINK_EVENTS_LISTENER 22
#define ZEXT_OBJECT_POOL_KIND_SMALL_PAYLOAD_BLOCK 23
#define ZEXT_OBJECT_POOL_KIND_MEDIUM_PAYLOAD_BLOCK 24
#define ZEXT_OBJECT_POOL_KIND_LARGE_PAYLOAD_BLOCK 25
#define ZEXT_OBJECT_POOL_KINDS 26

typedef struct zext_object_pool_kind_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  size_t slot_bytes;
  size_t slots;
  size_t in_use;
  size_t high_water;
  size_t refused;
  size_t bytes;
} zext_object_pool_kind_t;

/* The pool of one kind (a ZEXT_OBJECT_POOL_KIND_*) alone, in out: the bytes
 * of one of its slots, and while pools are reserved its slots, the bytes
 * those take (bytes), those in use, the most in use at once and the objects
 * it refused. Z_OK; _Z_ERR_NULL for a NULL out; Z_EINVAL for a struct_size
 * short of the struct or a number no kind has (a gap, or past the last);
 * ZEXT_ERR_UNSUPPORTED for a kind this build keeps no pool of (a session of
 * the cooperative engine lies in its own arena). A refusal writes nothing. */
#if defined(WZ_FEATURE_OBJECT_POOL) && WZ_FEATURE_OBJECT_POOL == 1
z_result_t zext_object_pool_kind(size_t kind, zext_object_pool_kind_t *out);
#endif

/* ================================================ the TLS library's memory
 *
 * In a library built with the tls-mbedtls capability (WZ_FEATURE_TLS_MBEDTLS
 * of the build's config: the tls/ link of the cooperative engine over Mbed
 * TLS), the first tls/ link of the process starts the TLS library on an
 * arena: by default a block of the heap the library sizes (4 MiB on a host),
 * or the memory the program placed before then. Once the library has started
 * on placed memory, the memory is the library's for the process: its
 * allocator is process-wide and what it made from it is lent for the
 * program's life. A build without the capability declares neither door. */
#if defined(WZ_FEATURE_TLS_MBEDTLS) && WZ_FEATURE_TLS_MBEDTLS == 1

/* Hand the TLS library the len bytes at base for its arena, which the
 * program must not touch until zext_tls_memory_release gives them back and,
 * once the library has started on them, never again. A second call before
 * the start replaces the first, whose memory is the program's again. Z_OK;
 * _Z_ERR_NULL for a NULL base; Z_EINVAL for a len of 0, or once the library
 * has started. A refusal takes nothing. */
z_result_t zext_tls_memory_place(void *base, size_t len);

/* Give the placed memory back while the library has not started on it, so
 * that the first start takes the heap's block. Z_OK, also with nothing
 * placed or when the library started without it; Z_EINVAL once the library
 * has started on the placed memory, which it keeps. */
z_result_t zext_tls_memory_release(void);
#endif /* WZ_FEATURE_TLS_MBEDTLS */

/* ================================================ the message catalog
 *
 * A deployment's messages, declared once as data: one JSON5 text names the
 * nodes, the e2e and segment profiles, and for each message its key
 * expression, its id, the nodes that publish and subscribe to it, its period
 * (none for an event message), its protection (a profile and the header
 * values), the senders a receiver binds its slots to, its instance key, its
 * replay depth, its supervision and its segment profile. The library reads
 * and judges it once; the program then asks, per message, for its entry and
 * for the pieces the other doors take, so one library serves every deployment
 * whose catalog it is given. The shape is deploy/message-catalog.schema.json.
 * Part of the unstable surface, and present only in a build with the
 * message-catalog capability; the doors that make a sender, a receiver or
 * supervision rows also need e2e-sender, e2e-receiver or e2e-supervision.
 *
 * A message and a node are named by their index: the place of the message in
 * the catalog's messages and of the node in its nodes. A catalog does not
 * change once read, so several threads may read one at once; a key expression
 * an entry points at lives as long as the catalog. */

#define ZEXT_MESSAGE_PUBLISHES 1  /* the node publishes the message */
#define ZEXT_MESSAGE_SUBSCRIBES 2 /* the node subscribes to it */

/* The bits of has: what an entry states. */
#define ZEXT_MESSAGE_HAS_PERIOD 1
#define ZEXT_MESSAGE_HAS_PROTECTION 2
#define ZEXT_MESSAGE_HAS_SENDERS 4
#define ZEXT_MESSAGE_HAS_INSTANCE_KEY 8
#define ZEXT_MESSAGE_HAS_REPLAY 16
#define ZEXT_MESSAGE_HAS_SUPERVISION 32
#define ZEXT_MESSAGE_HAS_SEGMENT_PROFILE 64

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
  uint16_t supervision_factor; /* 0 when its reception is not supervised */
  uint8_t has;            /* ZEXT_MESSAGE_HAS_* */
  uint8_t supervision_awaited; /* 1 when a stream can be lost before its
                                  first reception */
  uint32_t senders;       /* how many senders its receivers bind slots to */
  uint32_t reserved;
} zext_message_entry_t;

/* Read and judge the catalog text, against the process's
 * MESSAGE_CATALOG_ENTRIES (zext_runtime_limits_document) and the build's
 * REPLAY_DEPTH_MAX, E2E_SENDER_SLOTS,
 * INSTANCE_KEY_FIELDS and INSTANCES_PER_MESSAGE. this_ holds
 * the null state on every error; refusal may be NULL and, on
 * _Z_ERR_CONFIG_INVALID_VALUE (-89), holds why: the refusal's word (the
 * schema's `x-wz-refusals`, such as duplicate_id or replay_depth_out_of_range),
 * the JSON pointer to the place, and a sentence.
 *
 * Z_OK; Z_ERR_NULL for a NULL this_ or text; Z_EINVAL (-75) for text that is
 * not UTF-8; _Z_ERR_CONFIG_INVALID_VALUE for a catalog refused. */
#if defined(WZ_FEATURE_MESSAGE_CATALOG) && WZ_FEATURE_MESSAGE_CATALOG == 1
z_result_t zext_message_catalog_new(zext_owned_message_catalog_t *this_,
                                      const char *text,
                                      z_owned_string_t *refusal);

/* How many messages it declares; 0 for a NULL catalog. */
size_t zext_message_catalog_len(const zext_loaned_message_catalog_t *this_);

/* The index of the message put on key_expr, of the message of id, and of the
 * node called name. Z_OK; Z_ERR_INVALID (-1) when there is none; Z_EINVAL for
 * text that is not UTF-8; Z_ERR_NULL for a NULL argument. */
z_result_t zext_message_catalog_find(
    const zext_loaned_message_catalog_t *this_, const char *key_expr,
    size_t *out_index);
z_result_t zext_message_catalog_find_id(
    const zext_loaned_message_catalog_t *this_, uint32_t id,
    size_t *out_index);
z_result_t zext_message_catalog_node(
    const zext_loaned_message_catalog_t *this_, const char *name,
    size_t *out_node);

/* The entry of message index, written to out (zeroed on every error). Z_OK;
 * Z_ERR_INVALID for no such message; Z_ERR_NULL for a NULL argument. */
z_result_t zext_message_catalog_entry(
    const zext_loaned_message_catalog_t *this_, size_t index,
    zext_message_entry_t *out);

/* Whether node publishes or subscribes to message index: the
 * ZEXT_MESSAGE_PUBLISHES and _SUBSCRIBES bits, 0 for neither or no such
 * message or node. */
uint8_t zext_message_catalog_direction(
    const zext_loaned_message_catalog_t *this_, size_t index, size_t node);

/* The start delay every reception supervisor of the deployment is made with,
 * in milliseconds; 0 when the catalog states none. */
uint32_t zext_message_catalog_supervision_start_delay(
    const zext_loaned_message_catalog_t *this_);

/* With e2e-sender: the sender node protects message index with, from the
 * message's profile and header values and the node's address, made as
 * options says (NULL: the defaults); the handle zext_e2e_sender_new makes.
 * out holds the null state on every error; refusal may be NULL.
 *
 * Z_OK; Z_ERR_INVALID for no such message or node; Z_EINVAL for an unknown
 * rollover; _Z_ERR_CONFIG_INVALID_VALUE when the node does not publish the
 * message, the message is not protected or an option is refused, refusal
 * saying why; Z_ERR_NULL for a NULL catalog or out. */
#if defined(WZ_FEATURE_E2E_SENDER) && WZ_FEATURE_E2E_SENDER == 1
z_result_t zext_message_catalog_e2e_sender_new(
    const zext_loaned_message_catalog_t *this_, size_t index, size_t node,
    const zext_e2e_sender_options_t *options, zext_owned_e2e_sender_t *out,
    z_owned_string_t *refusal);
#endif

/* With e2e-receiver: the receiver node judges message index with, from the
 * message's profile and header values, with one slot per sender the entry
 * lists, bound to its identity, or one stream when it lists none; the handle
 * zext_e2e_receiver_new makes. out holds the null state on every error.
 *
 * Z_OK; Z_ERR_INVALID for no such message or node; ZEXT_ERR_UNSUPPORTED for
 * a message that lists senders in a build without e2e-sender-demux;
 * _Z_ERR_CONFIG_INVALID_VALUE when the node does not subscribe to the message
 * or it is not protected, refusal saying why; Z_ERR_NULL for a NULL catalog
 * or out. */
#if defined(WZ_FEATURE_E2E_RECEIVER) && WZ_FEATURE_E2E_RECEIVER == 1
z_result_t zext_message_catalog_e2e_receiver_new(
    const zext_loaned_message_catalog_t *this_, size_t index, size_t node,
    zext_owned_e2e_receiver_t *out, z_owned_string_t *refusal);
#endif

/* With e2e-supervision: how many rows a reception supervisor of node takes
 * for message index (one per sender the entry lists, else one), and the door
 * that adds them to supervisor: the message's period and factor, each row's
 * sender the index of the node that sends the stream (the number
 * zext_stream_supervisor_set_sender_present takes). The stream numbers are
 * written to out_streams in the order of the receiver's slots, and how many
 * to written.
 *
 * Z_OK; Z_ERR_OVERFLOW (-74) when capacity is less than the rows, before any
 * is added; Z_ERR_INVALID for no such message or node;
 * _Z_ERR_CONFIG_INVALID_VALUE when the node does not subscribe to the message
 * or its reception is not supervised; the code of
 * zext_stream_supervisor_add when the supervisor refuses a row, the rows
 * before it added and counted in written; Z_ERR_NULL for a NULL argument. */
#if defined(WZ_FEATURE_E2E_SUPERVISION) && WZ_FEATURE_E2E_SUPERVISION == 1
z_result_t zext_message_catalog_supervision_rows(
    const zext_loaned_message_catalog_t *this_, size_t index, size_t node,
    size_t *out_rows, z_owned_string_t *refusal);
z_result_t zext_message_catalog_supervise(
    const zext_loaned_message_catalog_t *this_, size_t index, size_t node,
    const zext_loaned_stream_supervisor_t *supervisor, uint32_t *out_streams,
    size_t capacity, size_t *written, z_owned_string_t *refusal);
#endif

const zext_loaned_message_catalog_t *zext_message_catalog_loan(
    const zext_owned_message_catalog_t *this_);
zext_moved_message_catalog_t *zext_message_catalog_move(
    zext_owned_message_catalog_t *this_);
void zext_message_catalog_drop(zext_moved_message_catalog_t *this_);
void zext_internal_message_catalog_null(
    zext_owned_message_catalog_t *this_);
bool zext_internal_message_catalog_check(
    const zext_owned_message_catalog_t *this_);
#endif /* WZ_FEATURE_MESSAGE_CATALOG */

/* ================================================ the payload of a catalog message
 *
 * A catalog message's payload set and read field by field, under .proto
 * files the program hands over when it runs: a program that knows its
 * messages by name and its fields by path, with no code generated for them.
 * It reads a SCHEMA once (the FileDescriptorSet protoc compiled the .proto
 * files into, or with proto-text every file of zext_proto_file_t, with what
 * each imports), makes a PAYLOAD for message index of a catalog, naming the
 * message type of the schema it is (its full name, package included), sets
 * values at field paths, encodes the protobuf bytes to put on the key
 * zext_message_payload_key_expr gives, decodes the bytes a sample carries
 * and reads values back. Part of the unstable surface, and present only in a
 * build with the message-payload capability, which implies message-catalog.
 *
 * A PATH names a field as the .proto file spells it, a field inside a message
 * field as holder.field, and an element of a repeated field by its index:
 * "origin.x", "path[2].y", "tags[0]". A value is set and read with an index
 * on a repeated field, which is counted and cleared without one. An element
 * is replaced below the list's length and appended at it. A map field and a
 * group are not addressed; a decoded map, and every field the schema does not
 * know, is kept as its wire bytes and encoded again.
 *
 * A VALUE goes into a field of its kind only: an integer into an integer or
 * enum field it fits (a closed proto2 enum takes only its values' numbers), a
 * double into a float or a double (a finite one a float cannot hold is
 * refused), a string into a string or into an enum by its value's name, bytes
 * into bytes. Setting a member of a oneof clears the others. A field that is
 * not set reads as protobuf reads it: one without presence (a proto3 singular
 * field not optional, not in a oneof, not a message) as its default, one with
 * presence, or any field of a message that is not there, as
 * ZEXT_ERR_PAYLOAD_ABSENT. The bytes are written in ascending field
 * number, a field without presence left out at its default, repeated numbers
 * packed in proto3 and unpacked in proto2 unless [packed = ...] says
 * otherwise; a proto2 required field that is not set refuses the encoding.
 *
 * A refused call returns one of the codes below, or Z_ERR_OVERFLOW (-74) for
 * a buffer too small or a storage with no room left, and changes nothing,
 * except a decode whose values do not fit the storage, which leaves the
 * payload empty; zext_message_payload_refusal gives the sentence of the
 * last refused call on the payload.
 *
 * STORAGE. A payload keeps its values in storage the program gives when it
 * makes the payload, the program's until the payload is dropped: fields
 * values (each value, each element of a repeated field, each message field
 * holding others and each field kept as the wire wrote it takes one) and
 * bytes bytes of strings, bytes and kept fields, in
 * zext_message_payload_storage_size(fields, bytes) bytes. Setting,
 * encoding, decoding and reading then take nothing from the heap.
 *
 * OWNERSHIP AND THREADS. A schema does not change once read and each payload
 * holds the schema it was made from, so a schema may be dropped while its
 * payloads live. A payload may be called from several threads, one call at a
 * time: each call holds its lock. */

#define ZEXT_ERR_PAYLOAD_PATH (-20)   /* the path names no field the payload
                                           addresses */
#define ZEXT_ERR_PAYLOAD_TYPE (-21)   /* a value of another type than the
                                           field's, or read as another */
#define ZEXT_ERR_PAYLOAD_RANGE (-22)  /* a value the field (or the reader)
                                           cannot hold, or an index past the
                                           end of its list */
#define ZEXT_ERR_PAYLOAD_ABSENT (-23) /* not set: a field with presence, a
                                           field of an absent message, a
                                           required field of an encoding */
#define ZEXT_ERR_PAYLOAD_WIRE (-24)   /* the bytes are not a message of the
                                           schema; the payload is as it was */

typedef struct zext_owned_payload_schema_t {
  void *_handle;
} zext_owned_payload_schema_t;
typedef struct zext_loaned_payload_schema_t {
  void *_handle;
} zext_loaned_payload_schema_t;
typedef struct zext_moved_payload_schema_t {
  zext_owned_payload_schema_t _this;
} zext_moved_payload_schema_t;

typedef struct zext_owned_message_payload_t {
  void *_handle;
} zext_owned_message_payload_t;
typedef struct zext_loaned_message_payload_t {
  void *_handle;
} zext_loaned_message_payload_t;
typedef struct zext_moved_message_payload_t {
  zext_owned_message_payload_t _this;
} zext_moved_message_payload_t;

/* Read the len bytes at bytes, a FileDescriptorSet (what protoc
 * --include_imports -o writes), into a schema. this_ holds the null state on
 * every error; on _Z_ERR_CONFIG_INVALID_VALUE (-89) refusal (which may be
 * NULL) holds why the bytes are refused. Z_ERR_NULL (-127) for a NULL this_,
 * or NULL bytes with a length. */
#if defined(WZ_FEATURE_MESSAGE_PAYLOAD) && WZ_FEATURE_MESSAGE_PAYLOAD == 1
z_result_t zext_payload_schema_from_descriptor_set(
    zext_owned_payload_schema_t *this_, const uint8_t *bytes, size_t len,
    z_owned_string_t *refusal);
#endif
#if defined(WZ_FEATURE_MESSAGE_PAYLOAD) && WZ_FEATURE_MESSAGE_PAYLOAD == 1 && \
    defined(WZ_FEATURE_PROTO_TEXT) && WZ_FEATURE_PROTO_TEXT == 1
/* Read every file (each with what it imports) into a schema, in a build with
 * proto-text. As above, and refusal holds the text reader's diagnostic;
 * Z_ERR_NULL also for NULL files with a count, or a file with a NULL name or
 * text; Z_EINVAL (-75) for text that is not UTF-8. */
z_result_t zext_payload_schema_new(zext_owned_payload_schema_t *this_,
                                     const zext_proto_file_t *files,
                                     size_t file_count,
                                     z_owned_string_t *refusal);
#endif
#if defined(WZ_FEATURE_MESSAGE_PAYLOAD) && WZ_FEATURE_MESSAGE_PAYLOAD == 1
const zext_loaned_payload_schema_t *zext_payload_schema_loan(
    const zext_owned_payload_schema_t *this_);
zext_moved_payload_schema_t *zext_payload_schema_move(
    zext_owned_payload_schema_t *this_);
void zext_payload_schema_drop(zext_moved_payload_schema_t *this_);
void zext_internal_payload_schema_null(zext_owned_payload_schema_t *this_);
bool zext_internal_payload_schema_check(
    const zext_owned_payload_schema_t *this_);
#endif

/* How a payload is made: storage_len bytes at storage (NULL when the size is
 * 0), at least zext_message_payload_storage_size(fields, bytes), the
 * program's and untouched until the payload is dropped. */
typedef struct zext_message_payload_options_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  uint8_t *storage;
  size_t storage_len;
  size_t fields; /* values held at once */
  size_t bytes;  /* bytes of strings, bytes and kept fields held at once */
} zext_message_payload_options_t;

/* No storage, no value and no byte. */
#if defined(WZ_FEATURE_MESSAGE_PAYLOAD) && WZ_FEATURE_MESSAGE_PAYLOAD == 1
void zext_message_payload_options_default(
    zext_message_payload_options_t *this_);

/* The storage a payload of fields values and bytes bytes takes, wherever it
 * begins; 0 for one whose size overflows, and for no value and no byte. */
size_t zext_message_payload_storage_size(size_t fields, size_t bytes);

/* An empty payload of message index of catalog, of the message type named
 * message in schema, keeping its values in the storage options gives. Z_OK;
 * Z_ERR_INVALID (-1) for a message the catalog has not;
 * _Z_ERR_CONFIG_INVALID_VALUE for a name the schema has no message of, a
 * storage shorter than zext_message_payload_storage_size gives or a size
 * that overflows, refusal saying why; Z_EINVAL for a name that is not UTF-8;
 * Z_ERR_NULL for a NULL argument or a NULL storage of a size. this_ holds the
 * null state on every error. */
z_result_t zext_message_payload_new(
    zext_owned_message_payload_t *this_,
    const zext_loaned_message_catalog_t *catalog, size_t index,
    const zext_loaned_payload_schema_t *schema, const char *message,
    const zext_message_payload_options_t *options,
    z_owned_string_t *refusal);

/* The key expression the payload's message is put on, valid while the
 * payload lives; NULL for a NULL payload. */
const char *zext_message_payload_key_expr(
    const zext_loaned_message_payload_t *this_);

/* Set the field path names. Z_OK; ZEXT_ERR_PAYLOAD_PATH, _TYPE or _RANGE;
 * Z_ERR_OVERFLOW when the storage has no room for the value; Z_EINVAL for a
 * path or a string that is not UTF-8; Z_ERR_NULL for a NULL argument (data
 * may be NULL with a len of 0). */
z_result_t zext_message_payload_set_int(
    const zext_loaned_message_payload_t *this_, const char *path,
    int64_t value);
z_result_t zext_message_payload_set_uint(
    const zext_loaned_message_payload_t *this_, const char *path,
    uint64_t value);
z_result_t zext_message_payload_set_double(
    const zext_loaned_message_payload_t *this_, const char *path,
    double value);
z_result_t zext_message_payload_set_bool(
    const zext_loaned_message_payload_t *this_, const char *path,
    bool value);
z_result_t zext_message_payload_set_string(
    const zext_loaned_message_payload_t *this_, const char *path,
    const char *value);
z_result_t zext_message_payload_set_bytes(
    const zext_loaned_message_payload_t *this_, const char *path,
    const uint8_t *data, size_t len);

/* Read the field path names into out, which is written only on Z_OK.
 * ZEXT_ERR_PAYLOAD_PATH, _TYPE, _RANGE or _ABSENT; Z_EINVAL; Z_ERR_NULL.
 * The string door writes the text and a NUL, the bytes door the bytes, and
 * len their length (without the NUL); when capacity is too small they answer
 * Z_ERR_OVERFLOW with len set and out untouched, so a capacity of 0 asks for
 * the length. The string door reads an enum field as its value's name. */
z_result_t zext_message_payload_get_int(
    const zext_loaned_message_payload_t *this_, const char *path,
    int64_t *out);
z_result_t zext_message_payload_get_uint(
    const zext_loaned_message_payload_t *this_, const char *path,
    uint64_t *out);
z_result_t zext_message_payload_get_double(
    const zext_loaned_message_payload_t *this_, const char *path,
    double *out);
z_result_t zext_message_payload_get_bool(
    const zext_loaned_message_payload_t *this_, const char *path,
    bool *out);
z_result_t zext_message_payload_get_string(
    const zext_loaned_message_payload_t *this_, const char *path,
    char *out, size_t capacity, size_t *len);
z_result_t zext_message_payload_get_bytes(
    const zext_loaned_message_payload_t *this_, const char *path,
    uint8_t *out, size_t capacity, size_t *len);

/* How many elements the repeated field path names holds (0 inside a message
 * that is not there); clear the field, or the one element, path names (the
 * elements after it moving down); clear every field. */
z_result_t zext_message_payload_count(
    const zext_loaned_message_payload_t *this_, const char *path,
    size_t *out);
z_result_t zext_message_payload_clear(
    const zext_loaned_message_payload_t *this_, const char *path);
z_result_t zext_message_payload_reset(
    const zext_loaned_message_payload_t *this_);

/* The protobuf bytes of the payload into out, their count into written.
 * Z_ERR_OVERFLOW when capacity is less, written then holding the count and
 * out untouched (a capacity of 0 asks for the size); ZEXT_ERR_PAYLOAD_ABSENT
 * for a required field not set; _Z_ERR_CONFIG_INVALID_VALUE for a packed
 * option the writer cannot act on. */
z_result_t zext_message_payload_encode(
    const zext_loaned_message_payload_t *this_, uint8_t *out,
    size_t capacity, size_t *written);
/* Replace the payload's values with those the bytes carry.
 * ZEXT_ERR_PAYLOAD_WIRE for bytes that are not a message of the schema,
 * the payload then as it was; Z_ERR_OVERFLOW for values the storage has no
 * room for, the payload then empty. */
z_result_t zext_message_payload_decode(
    const zext_loaned_message_payload_t *this_, const uint8_t *bytes,
    size_t len);
/* Why the last call on the payload was refused; the null state when it was
 * not. */
z_result_t zext_message_payload_refusal(
    const zext_loaned_message_payload_t *this_, z_owned_string_t *out);

const zext_loaned_message_payload_t *zext_message_payload_loan(
    const zext_owned_message_payload_t *this_);
zext_moved_message_payload_t *zext_message_payload_move(
    zext_owned_message_payload_t *this_);
void zext_message_payload_drop(zext_moved_message_payload_t *this_);
void zext_internal_message_payload_null(
    zext_owned_message_payload_t *this_);
bool zext_internal_message_payload_check(
    const zext_owned_message_payload_t *this_);
#endif

/* ================================================ the most memory a session holds
 *
 * What a session holds at most, part by part, computed from the limits it
 * opened under: the snapshot its open resolved from the config, the limits of
 * a document handed to zext_config_document included. A program reads it
 * once its session is open, to know what the limits it chose cost before the
 * session runs. Part of the unstable surface,
 * and present only in a build with the session-memory capability.
 *
 * THE ROWS. Each table the session keeps to a limit is two rows: the
 * table's storage (its entries, each the size of the table's own row type
 * as the library is built) and what each entry keeps beside the storage (a
 * key's text where the row does not hold it, a callback's box). Then the
 * session's handle, and each link's transmit queue, receive buffer and
 * reassembly, from the numbers the session's links were opened with. A row
 * names the limit, or the build's value, that sizes it (basis; empty for a
 * part every session has once).
 *
 * THE BOUNDS. A fixed table counts its capacity; a growable one its quota,
 * and the storage a vector that doubles as it fills may reach (twice the
 * entries, at least four), and a key's text up to the session's
 * MAX_KEYEXPR_BYTES, written as a string that doubles. A session that only
 * dials holds one link. A row the session holds to no bound (a quota of no
 * bound, a listener that accepts links to no bound, a PICO_FRAG_MAX_BYTES of
 * no bound) has bounded 0, and then so has the report: total_bytes is the
 * sum of the rows that are bounded.
 *
 * ENFORCED. 1 when the build also refuses past every row's count and entry
 * size, so that total_bytes is a bound the session cannot pass. Every table
 * refuses a key longer than the session's MAX_KEYEXPR_BYTES, whatever its
 * storage.
 *
 * What an engine makes beside the tables (its runtime, its threads, the
 * closures' captures) is sized by no limit and is outside the rows, as are
 * the objects behind the handles a program holds. */

typedef struct zext_session_memory_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  size_t total_bytes; /* the sum of the rows that are bounded */
  size_t rows;        /* rows zext_session_memory_row reports */
  uint8_t bounded;    /* 1 when every row is: total_bytes is then the most */
  uint8_t enforced;   /* 1 when the build refuses past every row as well */
  uint8_t reserved[6];
} zext_session_memory_t;

typedef struct zext_session_memory_row_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  const char *part;   /* what holds the bytes; static */
  const char *basis;  /* the limit or build value that sizes it; static */
  size_t count;       /* items; 0 when bounded is 0 */
  size_t entry_bytes; /* the bytes of one item */
  size_t total_bytes; /* count * entry_bytes; 0 when bounded is 0 */
  uint8_t bounded;    /* 1 when the row has a count */
  uint8_t enforced;   /* 1 when the build refuses past it */
  uint8_t reserved[6];
} zext_session_memory_row_t;

/* The most session holds, in out. A closed session reports what it held
 * while open. Z_OK; Z_ERR_NULL for a NULL out or a NULL session. */
#if defined(WZ_FEATURE_SESSION_MEMORY) && WZ_FEATURE_SESSION_MEMORY == 1
z_result_t zext_session_memory(const z_loaned_session_t *session,
                                 zext_session_memory_t *out);

/* Row index of what session holds, in out, rows counted from 0 in the order
 * zext_session_memory sums them. Z_OK; Z_ERR_NULL for a NULL out or a NULL
 * session; Z_EINVAL for an index past the last row, out then as it was. */
z_result_t zext_session_memory_row(const z_loaned_session_t *session,
                                     size_t index,
                                     zext_session_memory_row_t *out);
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
bool zext_locality_allows_local(z_locality_t locality);
bool zext_locality_allows_remote(z_locality_t locality);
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
  const char *mime;     /* the id's text, static; NULL for an id not in it */
  size_t mime_len;
  const uint8_t *schema; /* the schema, in the encoding; NULL for none */
  size_t schema_len;
} zext_encoding_parts_t;

/* The parts of encoding, in out. A NULL encoding reads as the default it is
 * taken for, zenoh/bytes with no schema. Z_OK; Z_ERR_NULL for a NULL out;
 * Z_EINVAL for a struct_size short of the struct, nothing written. */
#if defined(WZ_FEATURE_ENCODING_PARTS) && WZ_FEATURE_ENCODING_PARTS == 1
z_result_t zext_encoding_parts(const z_loaned_encoding_t *encoding,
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
void zext_publication_options_default(zext_publication_options_t *options);

/* Each door is its upstream twin when publication is NULL. Otherwise the
 * stated QoS is laid over the write's for this write alone (a publisher keeps
 * its own); the attachment is the write's (on a put, Z_EINVAL when its options
 * carry one too, both spent, nothing sent); a destination sends the write to
 * that node alone, on the one link that reaches it, to no multicast group and
 * to no subscriber of the session, admitted by the session's
 * targeted-publication policy (ZEXT_ERR_POLICY_OFF while it is off;
 * Z_ERR_INVALID for an all-zero id; ZEXT_ERR_UNSUPPORTED on a publisher's
 * write, whose reach is fixed when it is declared: zext_declare_publisher
 * below, or zext_put for a write of its own). The report is written last, on
 * every path that read the struct; a short report is Z_EINVAL, nothing sent. */
z_result_t zext_put(const z_loaned_session_t *session,
                    const z_loaned_keyexpr_t *keyexpr,
                    z_moved_bytes_t *payload, const z_put_options_t *options,
                    const zext_publication_options_t *publication);
z_result_t zext_delete(const z_loaned_session_t *session,
                       const z_loaned_keyexpr_t *keyexpr,
                       const z_delete_options_t *options,
                       const zext_publication_options_t *publication);
z_result_t zext_publisher_put(const z_loaned_publisher_t *publisher,
                              z_moved_bytes_t *payload,
                              const z_publisher_put_options_t *options,
                              const zext_publication_options_t *publication);
z_result_t zext_publisher_delete(const z_loaned_publisher_t *publisher,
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
void zext_publisher_declare_options_default(
    zext_publisher_declare_options_t *options);

/* z_declare_publisher when declaration is NULL or states no destination.
 * A destination makes every put and delete of the publisher go to that node
 * alone, on the one link that reaches it, to no multicast group and to no
 * subscriber of the session; its write filter and its matching listeners
 * count that node's subscribers alone, and its allowed_destination reads
 * back as Z_LOCALITY_REMOTE (Z_EINVAL for options declaring it
 * Z_LOCALITY_SESSION_LOCAL). Admitted by the session's targeted-publication
 * policy: ZEXT_ERR_POLICY_OFF while it is off; Z_ERR_INVALID for an all-zero
 * id; ZEXT_ERR_UNSUPPORTED from an engine that addresses no publisher. The
 * options' moved encoding is consumed on every path once publisher is a
 * valid out-parameter, and a refused declaration leaves publisher null. */
z_result_t zext_declare_publisher(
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
/* Writes every member, stated naming them all. Z_OK; Z_ERR_NULL for a NULL
 * publisher or out; Z_EINVAL for a struct_size short of the struct. */
z_result_t zext_publisher_settings(const z_loaned_publisher_t *publisher,
                                   zext_publisher_settings_t *out);
/* Changes the members stated names, from the publisher's next write on; a
 * write in flight on another thread is sent wholly with the settings before
 * or wholly with those after. allowed_destination is taken only as the one
 * the publisher has (ZEXT_ERR_UNSUPPORTED otherwise: its write filter and its
 * matching listeners count the reach it was declared with), so the settings
 * read back are taken whole. Refused, nothing changes: Z_ERR_NULL for a NULL
 * argument; Z_EINVAL for a short struct or a value the enum does not name;
 * ZEXT_ERR_UNSUPPORTED for a stated bit, a reserved byte or a byte past the
 * struct this library does not have. */
z_result_t zext_publisher_set_settings(const z_loaned_publisher_t *publisher,
                                       const zext_publisher_settings_t *settings);
/* Writes the encoding the publisher was declared with as zext_encoding_parts
 * writes one, its schema valid while the publisher stands. Z_ERR_INVALID for
 * a publisher declared with none, nothing written. */
z_result_t zext_publisher_encoding(const z_loaned_publisher_t *publisher,
                                   zext_encoding_parts_t *out);
#endif

/* ================================================ an advanced publisher's history
 *
 * An advanced publisher's cache keeps whole samples (key, payload, encoding,
 * attachment, timestamp, source info, kind) and answers zenoh's cache
 * queries with them on the reply QoS of its cache options. By default it
 * keeps them in its session's ring of cached samples, which every cache of
 * the session shares and which lets the oldest sample of any of them go for
 * a new one. A program can lend a cache bytes of its own instead, sized for
 * that publisher's depth, and choose what a full cache does with a new
 * sample. It can also set the clock one session's history stamps are read
 * from. An advanced subscriber holds the samples its recovery and its history
 * wait for in a span the library keeps for each subscriber
 * (ADVANCED_SUBSCRIBER_PENDING_BYTES); a program can lend one subscriber
 * bytes of its own for them instead, sized for that subscriber, with the same
 * choice of what full bytes do with a new sample. Part of the unstable
 * surface, in a library built with the advanced capability.
 *
 * LENT BYTES. bytes is on ZEXT_HISTORY_STORAGE_ALIGN and len is at least
 * zext_history_storage_size(1, 0); zext_history_storage_size(n, b) is what
 * holds n samples whose key, payload, encoding schema and attachment take b
 * bytes together. The library zeroes them and owns them from the door's call
 * until it calls release(release_context, bytes), once, on every path once
 * the struct was read: before the door returns when it refuses, and during
 * the publisher's or the subscriber's undeclare otherwise, after any answer
 * or hand-out still reading them finished. release may be NULL. A NULL
 * struct, or one whose struct_size the library refuses, is not read and not
 * released. A subscriber's bytes are at least
 * zext_advanced_subscriber_storage_size(1, 0).
 *
 * OVERFLOW. ZEXT_HISTORY_EVICT_OLDEST lets the oldest samples go for a new
 * one, past max_samples or the bytes. ZEXT_HISTORY_REFUSE_NEW keeps every
 * sample it holds: a put or delete it could keep only by letting one go
 * (max_samples kept, or its bytes full) is refused before anything is sent
 * or numbered, with _Z_ERR_SYSTEM_OUT_OF_MEMORY. */
#define ZEXT_HISTORY_STORAGE_ALIGN 8
#define ZEXT_HISTORY_EVICT_OLDEST 0 /* a full cache lets its oldest go */
#define ZEXT_HISTORY_REFUSE_NEW 1   /* a full cache refuses the new sample */

typedef void zext_history_release_fn(void *context, void *bytes);

typedef struct zext_history_storage_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  void *bytes;        /* the first byte, on ZEXT_HISTORY_STORAGE_ALIGN */
  size_t len;         /* how many bytes */
  zext_history_release_fn *release; /* gives the bytes back; may be NULL */
  void *release_context;            /* handed to release */
  uint8_t overflow; /* ZEXT_HISTORY_EVICT_OLDEST or ZEXT_HISTORY_REFUSE_NEW */
} zext_history_storage_t;

/* The bytes a history of samples samples (one at least) takes when each
 * sample's key, payload, encoding schema and attachment take at most
 * sample_bytes together; 0 when the size overflows. */
#if defined(Z_FEATURE_ADVANCED_PUBLICATION) && \
    Z_FEATURE_ADVANCED_PUBLICATION == 1
size_t zext_history_storage_size(size_t samples, size_t sample_bytes);
#endif

/* The bytes an advanced subscriber's hold-back takes to hold samples samples
 * (one at least) whose key, payload, encoding schema and attachment take at
 * most sample_bytes together, with the queue of what it stages to hand on;
 * 0 when the size overflows. */
#if defined(Z_FEATURE_ADVANCED_SUBSCRIPTION) && \
    Z_FEATURE_ADVANCED_SUBSCRIPTION == 1
size_t zext_advanced_subscriber_storage_size(size_t samples,
                                             size_t sample_bytes);
#endif

#if defined(Z_FEATURE_ADVANCED_PUBLICATION) && \
    Z_FEATURE_ADVANCED_PUBLICATION == 1
/* ze_declare_advanced_publisher whose cache keeps its samples in the bytes
 * storage lends. options must enable the cache; its max_samples bounds the
 * samples kept as the bytes do.
 *
 * Z_OK; what ze_declare_advanced_publisher answers; Z_ERR_NULL for a NULL
 * storage or bytes; Z_EINVAL for a struct_size refused, an unknown overflow,
 * bytes off their alignment or too few, or options with no cache;
 * ZEXT_ERR_UNSUPPORTED for a longer struct with a field this build lacks. */
z_result_t zext_declare_advanced_publisher_in(
    const z_loaned_session_t *session, ze_owned_advanced_publisher_t *pub,
    const z_loaned_keyexpr_t *keyexpr,
    const ze_advanced_publisher_options_t *options,
    const zext_history_storage_t *storage);
#endif

#if defined(Z_FEATURE_ADVANCED_SUBSCRIPTION) && \
    Z_FEATURE_ADVANCED_SUBSCRIPTION == 1
/* ze_declare_advanced_subscriber that holds the samples its recovery and its
 * history wait for in the bytes storage lends, and the queue of what it
 * stages to hand on beside them. A sample the bytes have no room for, under
 * ZEXT_HISTORY_EVICT_OLDEST, gives up the wait: what its source holds is
 * delivered first, in order, each hole given up told to the miss listeners,
 * and then it. Under ZEXT_HISTORY_REFUSE_NEW it is neither held nor
 * delivered and what is held stays: a sequenced source's sample is then a
 * hole its recovery asks for again, or tells the miss listeners of once
 * given up; a timestamped source's is lost, and counted
 * (zext_advanced_subscriber_losses).
 *
 * Z_OK; what ze_declare_advanced_subscriber answers; Z_ERR_NULL for a NULL
 * storage or bytes; Z_EINVAL for a struct_size refused, an unknown overflow,
 * bytes off their alignment or fewer than
 * zext_advanced_subscriber_storage_size(1, 0); ZEXT_ERR_UNSUPPORTED for a
 * longer struct with a field this build lacks. The callback is consumed on
 * every path once sub and callback are not NULL. */
z_result_t zext_declare_advanced_subscriber_in(
    const z_loaned_session_t *session, ze_owned_advanced_subscriber_t *sub,
    const z_loaned_keyexpr_t *keyexpr, z_moved_closure_sample_t *callback,
    ze_advanced_subscriber_options_t *options,
    const zext_history_storage_t *storage);

/* What an advanced subscriber lost that no miss listener could be told of,
 * as zext_advanced_subscriber_losses writes it. */
typedef struct zext_advanced_subscriber_losses_t {
  size_t struct_size;    /* sizeof this struct, set by the program */
  uint64_t unattributed; /* samples of no source lost since the subscriber
                            was declared; saturates */
} zext_advanced_subscriber_losses_t;

/* The samples sub lost that no miss listener could be told of: a sample of
 * no source (a timestamped publisher's, or one with neither a sequence
 * number nor a time) that it had no room to hold back or that could no
 * longer be handed on. A miss listener is told a hole by its source, which
 * these have none of; a sequenced source's loss is such a hole and is not
 * counted here.
 *
 * Z_OK and the count; Z_ERR_NULL for a NULL out or sub; Z_EINVAL for a
 * struct_size short of the struct. A refusal writes nothing. */
z_result_t zext_advanced_subscriber_losses(
    const ze_loaned_advanced_subscriber_t *sub,
    zext_advanced_subscriber_losses_t *out);
#endif

/* Set the clock the advanced publishers of session stamp their samples'
 * times from, in place of the session's own clock: every put and delete of
 * every advanced publisher of the session, declared before or after. A NULL
 * read gives the stamps back to the session's clock. The session's times
 * still never go back: a clock behind the last time it gave is stamped past
 * it. While read answers non-zero, a put or delete is refused with
 * _Z_ERR_TIMESTAMP_GENERATION_FAILED and nothing is sent. The clock is the
 * program's choice, so a trusted-only policy (zext_clock_report) does not
 * hold it back. read is called from whichever thread puts; context stays
 * valid while it is set. After a later call returns, the library starts no
 * call of the old clock; one already running may still be inside it.
 *
 * Z_OK; Z_ERR_NULL for a NULL session. */
#if defined(Z_FEATURE_ADVANCED_PUBLICATION) && \
    Z_FEATURE_ADVANCED_PUBLICATION == 1
z_result_t zext_session_history_clock(const z_loaned_session_t *session,
                                        zext_clock_read_fn *read,
                                        void *context);
#endif

/* ================================================ a session's region
 *
 * In a library built with the object-pool-region capability, a config may
 * name a region of the program's memory that the session opened from it
 * reserves its arena in, in place of the build's memory. The library keeps
 * its record of the region in the region's first
 * ZEXT_SESSION_REGION_HEAD_BYTES (zero when the program first hands it) and
 * lays the arena after them. The region is the session's from the open until
 * the session and every entity of it are dropped; one open at a time holds
 * it. An open whose arena does not fit is refused with
 * _Z_ERR_SYSTEM_OUT_OF_MEMORY before anything is bound or dialled, what it
 * asked recorded: a program sizes its region by an open that asks. */
#define ZEXT_SESSION_REGION_ALIGN 16
#define ZEXT_SESSION_REGION_HEAD_BYTES 64

typedef struct zext_session_region_state_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  size_t asked_bytes; /* what the last open asked of the region, head
                         included, fit or not */
  size_t held_bytes;  /* what a session's arena holds of it now, head
                         included; 0: the program's again */
} zext_session_region_state_t;

/* The session opened from config reserves its arena in the len bytes at
 * base. A second call replaces the first. Z_OK; _Z_ERR_NULL for a NULL
 * config or base; Z_EINVAL for a base not aligned to
 * ZEXT_SESSION_REGION_ALIGN, a len not past the head, or a head that is
 * neither zero nor a record of the library's (left as it is);
 * ZEXT_ERR_UNSUPPORTED on the tokio engine. z_open over a region another
 * open or a session holds, or too short for the arena, answers
 * _Z_ERR_SYSTEM_OUT_OF_MEMORY. */
#if defined(WZ_FEATURE_OBJECT_POOL_REGION) && WZ_FEATURE_OBJECT_POOL_REGION == 1
z_result_t zext_config_session_region(z_loaned_config_t *config, void *base,
                                      size_t len);

/* The library's record of the region at base, in out. Z_OK; _Z_ERR_NULL for
 * a NULL argument; Z_EINVAL for a struct_size short of the struct, a base
 * not aligned, or a head that holds no record. A refusal writes nothing. */
z_result_t zext_session_region_state(const void *base,
                                     zext_session_region_state_t *out);
#endif

/* ================================================ the extension interface
 *
 * What the doors of the additional features (end-to-end protection,
 * reception supervision, instance keys, the replay cache, the message
 * catalog) ask of the library beyond the drop-in API, as a versioned C
 * interface: those doors reach a session through the drop-in API and these
 * functions only, so a library of those features built apart from this one
 * calls the same. Part of the unstable surface, and present only in a build
 * with any of those capabilities; zext_interface_session_facts also needs
 * the query plane, which every door that reads it has, and
 * zext_interface_declare_history_queryable the replay cache.
 *
 * Each struct states its size in its first field: the caller sets
 * struct_size to the size of the struct it was compiled with; the library
 * refuses a struct smaller than its own version's with Z_EINVAL and writes
 * nothing, and otherwise writes the fields of its version and sets
 * struct_size to the bytes it wrote. The major version moves when a function
 * or a field changes meaning or goes, the minor when one is added, a field
 * always at the end of its struct: a caller written against major M and
 * minor N runs over a library of major M and minor N or later. Nothing one
 * side allocates is freed by the other. */

#define ZEXT_INTERFACE_MAJOR 1
#define ZEXT_INTERFACE_MINOR 4

typedef struct zext_interface_version_t {
    uint32_t struct_size;
    uint16_t major;
    uint16_t minor;
} zext_interface_version_t;

/* Z_OK; Z_ERR_NULL for a NULL out; Z_EINVAL as above. */
#if (defined(WZ_FEATURE_E2E_SENDER) && WZ_FEATURE_E2E_SENDER == 1) || \
    (defined(WZ_FEATURE_E2E_RECEIVER) && WZ_FEATURE_E2E_RECEIVER == 1) || \
    (defined(WZ_FEATURE_E2E_SUPERVISION) && \
    WZ_FEATURE_E2E_SUPERVISION == 1) || (defined(WZ_FEATURE_INSTANCE_KEY) && \
    WZ_FEATURE_INSTANCE_KEY == 1) || (defined(WZ_FEATURE_MESSAGE_CATALOG) && \
    WZ_FEATURE_MESSAGE_CATALOG == 1) || (defined(WZ_FEATURE_REPLAY_CACHE) && \
    WZ_FEATURE_REPLAY_CACHE == 1)
z_result_t zext_interface_version(zext_interface_version_t *out);
#endif

#define ZEXT_REPLAY_SHAPE_FRAME_PER_SAMPLE 0 /* one reply per frame */
#define ZEXT_REPLAY_SHAPE_SEGMENTED 1        /* a frame as its pieces */
#define ZEXT_REPLAY_LIVE_DELIVER 0           /* live samples as they come */
#define ZEXT_REPLAY_LIVE_HOLD_BACK 1         /* after the first round */

/* What the library says of a session, a closed one included (closed is then
 * 1): its replay policies (replay-reply-shape, replay-serve-holds-sends as 1
 * on and 0 off, replay-live-before-answer), whether a get it asks may be
 * addressed to one node (targeted-query on, in a build whose domain of it
 * holds on), how many queries one querier of it may have in flight (0 for no
 * bound), and how many frames one instance's ring of a replay cache made on it
 * may keep (REPLAY_DEPTH_MAX, 0 for no bound; added in minor version 1). 32
 * bytes on a 64-bit target, 24 on a 32-bit one.
 *
 * Z_OK; Z_ERR_NULL for a NULL out, a NULL session or the gravestone;
 * Z_EINVAL as above. */
typedef struct zext_session_facts_t {
    uint32_t struct_size;
    uint8_t closed;
    uint8_t replay_reply_shape;
    uint8_t replay_serve_holds_sends;
    uint8_t replay_live_before_answer;
    uint8_t targeted_query;
    uint8_t reserved[7];
    size_t querier_max_pending_queries;
    size_t replay_depth_max;
} zext_session_facts_t;
#if ((defined(WZ_FEATURE_E2E_SENDER) && WZ_FEATURE_E2E_SENDER == 1) || \
    (defined(WZ_FEATURE_E2E_RECEIVER) && WZ_FEATURE_E2E_RECEIVER == 1) || \
    (defined(WZ_FEATURE_E2E_SUPERVISION) && \
    WZ_FEATURE_E2E_SUPERVISION == 1) || (defined(WZ_FEATURE_INSTANCE_KEY) && \
    WZ_FEATURE_INSTANCE_KEY == 1) || (defined(WZ_FEATURE_MESSAGE_CATALOG) && \
    WZ_FEATURE_MESSAGE_CATALOG == 1) || (defined(WZ_FEATURE_REPLAY_CACHE) && \
    WZ_FEATURE_REPLAY_CACHE == 1)) && defined(Z_FEATURE_QUERY) && \
    Z_FEATURE_QUERY == 1
z_result_t zext_interface_session_facts(const z_loaned_session_t *session,
                                          zext_session_facts_t *out);
#endif

/* What the library says of the process's runtime: the rows its limits lend
 * each machine a door of the additional features makes, how many messages
 * one message catalog may declare (MESSAGE_CATALOG_ENTRIES) and how many
 * streams one reception supervisor may hold (E2E_SUPERVISED_STREAMS). A door
 * asks it when it makes a machine, so the process's limits are taken from
 * then on (zext_runtime_limits_document). Added in minor version 2. 24
 * bytes on a 64-bit target, 16 on a 32-bit one.
 *
 * Z_OK; Z_ERR_NULL for a NULL out; Z_EINVAL as above, nothing taken. */
typedef struct zext_runtime_facts_t {
    uint32_t struct_size;
    uint32_t reserved;
    size_t message_catalog_entries;
    size_t e2e_supervised_streams;
} zext_runtime_facts_t;
#if (defined(WZ_FEATURE_E2E_SENDER) && WZ_FEATURE_E2E_SENDER == 1) || \
    (defined(WZ_FEATURE_E2E_RECEIVER) && WZ_FEATURE_E2E_RECEIVER == 1) || \
    (defined(WZ_FEATURE_E2E_SUPERVISION) && \
    WZ_FEATURE_E2E_SUPERVISION == 1) || (defined(WZ_FEATURE_INSTANCE_KEY) && \
    WZ_FEATURE_INSTANCE_KEY == 1) || (defined(WZ_FEATURE_MESSAGE_CATALOG) && \
    WZ_FEATURE_MESSAGE_CATALOG == 1) || (defined(WZ_FEATURE_REPLAY_CACHE) && \
    WZ_FEATURE_REPLAY_CACHE == 1)
z_result_t zext_interface_runtime_facts(zext_runtime_facts_t *out);

/* Where the bytes of a payload are, in place: the library keeps a payload in
 * one buffer, so the view is the whole payload, copied from nothing and
 * valid while the loan is; an empty payload is a length of 0.
 *
 * Z_OK; Z_ERR_NULL for a NULL data or len, and for a NULL payload or the
 * gravestone, with *data NULL and *len 0. */
z_result_t zext_interface_bytes_view(const z_loaned_bytes_t *bytes,
                                       const uint8_t **data, size_t *len);

/* Run body(context) on the calling thread as one of the program's callbacks:
 * a call of this library that waits for the program's callbacks to finish
 * (an undeclare, a close) and is made from inside body returns without
 * waiting, as it does from a callback the library runs itself, since the
 * wait would be for the callback that is waiting.
 *
 * Z_OK once body returned; Z_ERR_NULL for a NULL body, which runs nothing;
 * _Z_ERR_SYSTEM_OUT_OF_MEMORY, running nothing, when the library marks the
 * threads in callbacks in a table of fixed room (a build without std) and
 * other threads fill it (zext_callbacks_refused). */
z_result_t zext_interface_run_in_callback(void (*body)(void *context),
                                            void *context);

/* z_declare_queryable, but as a history cache's (a replay publisher's): the
 * queryable's row is one the session's open kept for caches
 * (MAX_HISTORY_QUERYABLES) while the session's share of them has one, and
 * otherwise one of MAX_QUERYABLES, as an application's queryable takes.
 * Answers, and consumes callback, as z_declare_queryable does. Added in minor
 * version 4. */
#if defined(WZ_FEATURE_REPLAY_CACHE) && WZ_FEATURE_REPLAY_CACHE == 1
z_result_t zext_interface_declare_history_queryable(
    const z_loaned_session_t *session, z_owned_queryable_t *queryable,
    const z_loaned_keyexpr_t *keyexpr, z_moved_closure_query_t *callback,
    const z_queryable_options_t *options);
#endif

/* The major version, as the name of a function that answers it: a library of
 * the additional features built apart from this one calls it, so the system's
 * loader does not load that library over a library of another major version,
 * whose function has another name. */
uint16_t zext_interface_major_1(void);

/* ================================================ one library or two
 *
 * The doors of the additional features are in this library (the default
 * build) or in a library of their own beside it, built from the same sources
 * and the same feature list: the core and the additional library, which
 * reaches the core through the drop-in API and the extension interface above only. A
 * program is written the same for both: it links the one library, or the two.
 *
 * ACROSS THE TWO. A handle is opaque to the side that did not make it; what a
 * library allocates, that library frees (a refusal string an additional door
 * writes is made by the core's z_string_* and dropped by the program with the
 * core's z_string_drop; storage the program hands a door stays the program's);
 * no object of a language runtime (a FILE, a heap block of one C runtime to be
 * freed by another, a Rust value) crosses; and the version of the interface is
 * asked, by the loader through zext_interface_major_1 and at run time below.
 *
 * The version of the extension interface the doors of the additional features
 * were built against, written into out (struct_size set as above), compared
 * with the version this library's core answers. Present in a build with any
 * of those capabilities, in whichever library holds the doors.
 *
 * Z_OK when the core answers the same major version and the same or a later
 * minor one; ZEXT_ERR_UNSUPPORTED (-3) when it does not, out written all the
 * same with the version the doors need; Z_ERR_NULL for a NULL out; Z_EINVAL
 * for a struct_size smaller than the struct, nothing written. */
z_result_t zext_additional_interface(zext_interface_version_t *out);
#endif

#ifdef __cplusplus
}
#endif

#endif /* ZEXT_H */

