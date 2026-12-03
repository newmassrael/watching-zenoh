/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * zext/session.h -- the drive of a session: the periodic run API, its tasks,
 * and a session opened with its declarations.
 *
 * Part of zext.h, whose opening comment states the rules every declaration
 * here follows; a program includes zext.h after zenoh-pico.h.
 */

#ifndef INCLUDE_ZEXT_SESSION_H
#define INCLUDE_ZEXT_SESSION_H

#include "errors.h"

#ifdef __cplusplus
extern "C" {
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

/* The step answers ZEXT_ERR_READ_TASK_RUNS (errors.h) when the read task
 * runs and steps the session itself. */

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
 * read; ZEXT_ERR_SESSION_CLOSED for a closed session; ZEXT_ERR_UNSUPPORTED on
 * the tokio engine, which runs the session on a thread of its own; ZEXT_ERR_NULL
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
 *                session so answers ZEXT_ERR_SESSION_CLOSED, as every step after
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
 *                refused with ZEXT_ERR_TRANSPORT_NOT_AVAILABLE, and nothing of
 *                it is sent. A session that only joins a group takes writes
 *                from the step that sent the group its first JOIN.
 *   unstepped,   the session reads nothing and sends no keep-alive: a peer
 *                ends it when its lease runs out, and the next step dials
 *                again. Step it at least once per keep-alive interval.
 *
 * zp_start_read_task on such a session answers ZEXT_ERR_APP_DRIVEN. A session
 * the library drives is refused (ZEXT_ERR_NOT_DRIVE_THREAD) a transport that
 * an application-driven session holds bound to its drive thread. */

/* The codes of THE DRIVE OF A SESSION, ZEXT_ERR_APP_DRIVEN,
 * ZEXT_ERR_NOT_DRIVE_THREAD and ZEXT_ERR_STEP_REENTERED, are in errors.h. */

#if defined(Z_FEATURE_MULTI_THREAD) && Z_FEATURE_MULTI_THREAD == 1 && \
    defined(WZ_FEATURE_CONFIG_DRIVE) && WZ_FEATURE_CONFIG_DRIVE == 1
typedef uint8_t zext_drive_t;
#define ZEXT_DRIVE_LIBRARY 0     /* the read task drives it (default) */
#define ZEXT_DRIVE_APPLICATION 1 /* the application steps it */

/* Z_OK; ZEXT_ERR_NULL for a NULL config; Z_EINVAL for a value that is neither;
 * ZEXT_ERR_UNSUPPORTED for ZEXT_DRIVE_APPLICATION on the tokio engine. A
 * second call replaces the first. */
z_result_t zext_config_drive(z_loaned_config_t *config, zext_drive_t drive);
#endif

#if defined(Z_FEATURE_MULTI_THREAD) && Z_FEATURE_MULTI_THREAD == 1 && \
    defined(WZ_FEATURE_SESSION_STEP) && WZ_FEATURE_SESSION_STEP == 1

/* What a step did and left, sized by the program (SIZED STRUCTS, in
 * zext.h): 24 bytes on a 64-bit target, 20 on a 32-bit one. next_due_ms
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
 * are zext_session_step's, ZEXT_ERR_NULL for a NULL report, and Z_EINVAL for a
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
 * library holds nothing of the thread. Every door answers ZEXT_ERR_NULL for a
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
 * ZEXT_ERR_SESSION_CLOSED for a closed session. */
z_result_t zext_session_task_arm(const z_loaned_session_t *session,
                                 size_t index);

/* Run armed task index on the calling thread until it is told to stop or the
 * session ends. Z_OK once the run ended, also for a task stopped before its
 * run began; Z_EINVAL for a task not armed or run already;
 * ZEXT_ERR_SESSION_CLOSED for a session closed before the run began. */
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
 * stay out of an application's reach. Z_OK; ZEXT_ERR_NULL for a NULL session;
 * Z_EINVAL for a share past the rows kept, nothing changed;
 * ZEXT_ERR_SESSION_CLOSED for a closed session; ZEXT_ERR_UNSUPPORTED on the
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
 * ZEXT_ERR_GENERIC when a link was not taken in time, none then held;
 * ZEXT_ERR_INVALID for a take while a hold is held, a let go with none held or
 * from another thread; ZEXT_ERR_SESSION_CLOSED; ZEXT_ERR_UNSUPPORTED where the
 * engine keeps no such hold (the tokio engine, the single-threaded arm);
 * ZEXT_ERR_NULL for a NULL session. */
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
 * is taken: ZEXT_ERR_NULL for a NULL session, a NULL array of a count, a NULL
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
 * answer is the first step's that was not Z_OK. ZEXT_ERR_NULL for a NULL session
 * or a NULL array of a count; Z_EINVAL for an array whose sizes
 * zext_open_declared refuses, nothing undeclared then. */
z_result_t zext_close_declared(z_loaned_session_t *session,
                               zext_declaration_t *declarations, size_t count);
#endif

#ifdef __cplusplus
}
#endif

#endif /* INCLUDE_ZEXT_SESSION_H */
