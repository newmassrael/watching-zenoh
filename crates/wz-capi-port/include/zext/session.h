/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * zext/session.h -- the drive of a session: the periodic run API, its tasks,
 * and a session opened and closed with its declarations.
 *
 * Part of zext.h, whose opening comment states the rules every declaration
 * here follows; a program includes zext.h after zenoh-pico.h.
 */

#ifndef INCLUDE_ZEXT_SESSION_H
#define INCLUDE_ZEXT_SESSION_H

#include "api.h"
#include "errors.h"
#include "open_table.h"

#ifdef __cplusplus
extern "C" {
#endif

/* ================================================ constants */

/* How a session is driven (zext_config_set_drive). */
typedef uint8_t zext_drive_t;
#define ZEXT_DRIVE_LIBRARY ((zext_drive_t)0)     /* the read task drives it (default) */
#define ZEXT_DRIVE_APPLICATION ((zext_drive_t)1) /* the application steps it */

/* The kinds of entity a zext_declaration_t names, each with the member of
 * its data union that kind reads. */
typedef uint8_t zext_declaration_kind_t;
#define ZEXT_DECLARE_SUBSCRIBER ((zext_declaration_kind_t)0) /* data.subscriber */
#define ZEXT_DECLARE_QUERYABLE ((zext_declaration_kind_t)1)  /* data.queryable */
#define ZEXT_DECLARE_PUBLISHER ((zext_declaration_kind_t)2)  /* data.publisher */
#define ZEXT_DECLARE_TOKEN ((zext_declaration_kind_t)3)      /* data.token */

/* ================================================ the periodic run API
 *
 * This section states the order in which a program that runs its own
 * scheduler calls zenoh-pico's run API on the pico C ABI, and what each call
 * does. Its one function of this library's own, declared at its end, steps a
 * session the program opened without its read task.
 * @arm(multi-threaded)
 * The example periodic.c runs it.
 * @arm-end
 * The example group_cycle.c steps a member of a group that sends at set times.
 *
 *   1 open       z_open.
 * @arm(multi-threaded)
 *                The read task starts with the session unless the open
 *                options say not to.
 *   2 tasks      zp_start_read_task if the open did not; a program may open
 *                without it, declare, then start it.
 *                zp_start_lease_task / zp_stop_lease_task start and stop the
 *                session's own lease task where its lease-beside-read policy
 *                is on; elsewhere they answer Z_OK and do nothing, as in
 *                zenoh-pico 1.10.
 * @arm-end
 * @arm(single-threaded)
 *   2 tasks      None.
 * @arm-end
 *   3 declare    A subscriber the program reads on its own thread hands its
 *                samples to a ring or fifo channel; the program pulls with
 *                the channel's try_recv until Z_CHANNEL_NODATA.
 *                Then, once, zp_batch_start: the window stays open until
 *                zp_batch_stop. A start on a window already open answers
 *                ZEXT_ERR_GENERIC (-128) and the window stays as it is.
 *   4 each cycle The cycle's puts, zp_batch_flush: the puts leave together
 *                at the flush, and the window stays open.
 * @arm(single-threaded)
 *                Then zext_session_step with the milliseconds until the next
 *                cycle, or zp_spin_once, which is told no time.
 * @arm-end
 * @arm(multi-threaded)
 *                In a session opened without the read task: then
 *                zext_session_step.
 * @arm-end
 *                Then pull the channels.
 *                Then wait for the cycle's absolute deadline (z_clock_now,
 *                z_clock_advance_ms) with z_condvar_wait_until or a sleep.
 * @arm(multi-threaded)
 *   5 end        zp_batch_stop, the undeclarations, zp_stop_read_task if
 *                wanted, z_close.
 * @arm-end
 * @arm(single-threaded)
 *   5 end        zp_batch_stop, the undeclarations, z_close.
 * @arm-end
 *
 * WHERE THE WORK IS DONE.
 * @arm(single-threaded)
 * The library does its work in the calls: zp_read and zp_spin_once read and
 * run the callbacks on the caller's thread, and zp_send_keep_alive sends one,
 * so a callback runs only inside a call of the program's.
 * @arm-end
 * @arm(multi-threaded)
 * zenoh-pico has no call that steps the session on the program's thread: the
 * program sends and pulls, the read task does the rest. This library has one,
 * zext_session_step: it carries both ways, and the program picks one at each
 * open.
 * @arm-end
 */

/* The codes of THE DRIVE OF A SESSION below, ZEXT_ERR_APP_DRIVEN,
 * ZEXT_ERR_NOT_DRIVE_THREAD and ZEXT_ERR_STEP_REENTERED, and the step's
 * ZEXT_ERR_READ_TASK_RUNS, are in errors.h. */

/* What a step did and left, sized by the program (SIZED STRUCTS, in
 * zext.h): 24 bytes on a 64-bit target, 20 on a 32-bit one. next_due_ms
 * is how long the session can go unstepped, in milliseconds of its clock (its
 * time base's when the config names one): 0 with input held for the next
 * step, UINT32_MAX with nothing due; a program sleeps until then, or until
 * its own work or its transport's input, and steps again. sends_not_made
 * counts the datagrams to a group not sent since the last report because
 * another thread than the drive thread made them, on a group's link that does
 * not hold them; writes_not_sent the puts, deletes and gets refused since the
 * last report for want of a transport; faces_up the links up after the step,
 * each link whose handshake completed and each group joined, above 0 once an
 * application-driven open that dials or joins is done. */
typedef struct zext_session_step_report_t {
  size_t struct_size;
  uint32_t next_due_ms;
  uint32_t sends_not_made;
  uint32_t writes_not_sent;
  uint32_t faces_up;
} zext_session_step_report_t;

/* One step of a session the program runs on its own cycle, on the calling
 * thread: the session reads what its links hold, keeps each lease, dials a lost
 * link again, runs what is due, and hands what it read to the callbacks before
 * the call returns. How long it waits for input is by the drive the open chose:
 *
 *   ZEXT_DRIVE_LIBRARY      at most timeout_ms milliseconds, and no longer than
 *                           until input comes (0: only what is ready now; the
 *                           session's own wait on a quiet link bounds it as
 *                           well). While a dial is under way the same
 *                           timeout_ms bounds the wait for its answer, and a
 *                           step with 0 returns at once.
 *   ZEXT_DRIVE_APPLICATION  not at all: timeout_ms is not read, and every step
 *                           returns at once (THE DRIVE OF A SESSION, below).
 *                           The waiting is the program's: between two steps it
 *                           sleeps for the next_due_ms of the report, or until
 *                           its own transport has input or it has work of its
 *                           own, whichever is first. A program that steps again
 *                           without sleeping keeps one core busy. The library
 *                           tells it of no input on the system's sockets, so
 *                           over those it sleeps no longer than it can leave
 *                           input unread.
 *
 * A step reads what is there for it, on every link and group, until nothing
 * is left or its time is out. One that waits for nothing, with a timeout_ms of
 * 0 or in a session the application drives, ends where input never runs out
 * once a millisecond went by and it read 256 batches of a link or a group, so
 * it returns however fast its peer sends. Input it may have left makes
 * next_due_ms 0, and the next step goes on with it.
 * @arm(single-threaded)
 * zp_read and zp_spin_once read alike, their time the config's read wait; a
 * zp_read asked for a single batch reads that one.
 * @arm-end
 * @arm(multi-threaded)
 * A time another thread sets while the session's read waits, a get's deadline
 * or the first run of a periodic job, ends the wait when it comes. In a session
 * whose one transport is a group, with no link and no port it listens on, the
 * read waits on the group alone, and such a time that comes before that wait
 * ends is served when it does, at most 100 ms late. A time set before the wait
 * began is kept there too.
 * @arm-end
 *
 * A program that sends a value at set times gives the step the milliseconds
 * until the next one, 0 where one is due already (ZEXT_DRIVE_LIBRARY):
 *
 *   zext_session_step(z_loan(session), ms_until_next(), NULL);
 *   while (ms_until_next() == 0) {
 *       send_the_value();
 *   }
 *
 * A program that sends often in a group steps so: each node reads the others
 * between its own values, and none has more than what is due to send at once.
 * @arm(single-threaded)
 * zp_spin_once is told no such time and keeps zenoh-pico's promise: with
 * nothing to read it waits as long as the config has a read wait, 100 ms
 * unless stated, and a value that falls due meanwhile is late by as much.
 * Where several nodes of a group are stepped so, the first value of one wakes
 * the others, and all send at once what each owes: more than a node's receive
 * buffer may hold, and its system drops the rest.
 * @arm-end
 *
 * A reply its callbacks make waits for nothing under either drive: since
 * revision @abi-revision(callback-reply-waits)
 * one its link has no room for, past those the library keeps for that link, is
 * refused at once whatever the callback-reply-waits policy says, and is counted
 * lost there (messages_lost_this_life, zext/links.h).
 * @arm(multi-threaded)
 * The program picks it at the open: z_open with auto_start_read_task false in
 * its z_open_options_t, then a step each cycle where the read task would run.
 * @arm-end
 * @arm(single-threaded)
 * There is no read task, so no step answers ZEXT_ERR_READ_TASK_RUNS: the step
 * is zp_spin_once with a bound on its wait and a report, and the program may
 * use either.
 * @arm-end
 * Of steps made from two threads at once, one steps the session and the other
 * reads nothing and returns Z_OK at once, its report written, as a step made
 * inside a callback does; under the concurrent-reads policy a step with a
 * timeout_ms waits its turn and steps it too. Each sample is handed out once.
 * @arm(single-threaded)
 * The library takes one call at a time.
 * @arm-end
 * report, when it is not NULL, is written what the step did and left, only
 * with Z_OK and no further than its struct_size: set struct_size first, e.g.
 * zext_session_step_report_t r = {.struct_size = sizeof r};.
 *
 * Z_OK once the step ran; ZEXT_ERR_SESSION_CLOSED for a closed session, or why
 * its links did not come up (link-activation at-first-run);
 * ZEXT_ERR_UNSUPPORTED from a library that runs every session on a thread of
 * its own; ZEXT_ERR_NULL for a NULL session; Z_EINVAL for a report whose
 * struct_size is short of the base, the session not stepped then.
 * @arm(multi-threaded)
 * ZEXT_ERR_READ_TASK_RUNS while the session's read task runs (the open started
 * it, or zp_start_read_task did since), nothing read.
 * @arm-end
 * Requires: session-step alone. Stable. */
#if defined(ZEXT_FEATURE_SESSION_STEP) && ZEXT_FEATURE_SESSION_STEP == 1
ZEXT_API z_result_t ZEXT_CALL
zext_session_step(const z_loaned_session_t *session, uint32_t timeout_ms,
                  zext_session_step_report_t *report);
#endif

/* THE DRIVE OF A SESSION, chosen at the open.
 * By default the library drives a session: its read task reads, keeps the
 * lease and the keep-alive, dials a lost link again and runs the callbacks.
 * A config given ZEXT_DRIVE_APPLICATION opens a session the application
 * drives instead:
 *
 *   the open     starts no read task, whatever its options say, and only
 *                begins the dial: it returns Z_OK with the link not up yet,
 *                and the steps that follow complete the handshake. A config
 *                that names no locator, which an open would scout for, is
 *                refused with ZEXT_ERR_UNSUPPORTED.
 *   one reader   reads the session: the program's steps on its drive
 *                thread. The concurrent-reads policy orders several readers
 *                and has nothing to hear here, so a config that states it
 *                on opens as one that states it off, and a path that asks a
 *                receive task (zext_config_set_path), which no read task
 *                would start, is refused at the open as on a session whose
 *                concurrent-reads policy is off; one that asks a lease task
 *                (lease_apart), which runs beside the read task alone, is
 *                refused at the open with ZEXT_ERR_CONFIG_INVALID_VALUE.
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
 *                locators (Z_CONFIG_CONNECT_EXIT_ON_FAILURE_KEY) or nothing else
 *                is left to listen on or join. A config that states neither
 *                connect key has it dialled again without end, a client's as
 *                a peer's, since the open returned before it could fail;
 *                otherwise it is passed over and never dialled again. A group
 *                reported closed while the open is under way fails the open
 *                as a group whose link did not open. A step that ends the
 *                session so answers ZEXT_ERR_SESSION_CLOSED, as every step after
 *                it does. Where Z_CONFIG_LISTEN_TIMEOUT_KEY is -1 the tries
 *                never end, so an open whose listener or group the program
 *                keeps refusing does not return, as zenoh-pico's does not.
 *   the thread   that called z_open is the session's drive thread. Every call
 *                the library makes into the program's transport for a link of
 *                the session (open, send, close, drained) is made on it,
 *                inside a call of the application's; a send another thread
 *                makes is held and written at the next step. The transport
 *                may carry other sessions beside it (THREADS, in
 *                zext/transport.h), the calls for their links made where each
 *                is driven. A close or a drained that work
 *                on another thread makes due is made by the next step that
 *                runs, however it ends; next_due_ms does not count it, so a
 *                program that wants it made sooner wakes its drive thread
 *                to step, as for a send. A step, zext_session_step, and
 *                z_close are refused on any other thread with
 *                ZEXT_ERR_NOT_DRIVE_THREAD, and a step from inside a step or
 *                a transport call with ZEXT_ERR_STEP_REENTERED. Drop the
 *                session on its drive thread too.
 *   no call      waits for a transport event: a step waits for nothing,
 *                whatever its timeout_ms, and the program sleeps between
 *                steps (zext_session_step, above); a
 *                send the transport cannot take now is held in the link's
 *                send ring and refused past it, the ring holding one batch
 *                at the least. A put or a delete that may be dropped
 *                (Z_CONGESTION_CONTROL_DROP) answers Z_OK where a link
 *                took it, and ZEXT_ERR_TRANSPORT_TX_FAILED where none did,
 *                whatever the peer-drop-told policy says, since the
 *                program is the one to make it again; each link
 *                that did not take it counts it in messages_lost_this_life
 *                (zext/links.h), one made again as another. One that may
 *                not be dropped (Z_CONGESTION_CONTROL_BLOCK) is refused
 *                with ZEXT_ERR_TRANSPORT_TX_FAILED where any link had no
 *                room for it: each such link counts it where another took
 *                it, and none does where no link did. A put whose
 *                fragments the ring does not hold at once stops at the
 *                first fragment it has no room for, the ones before it
 *                sent; refused, the same put made again after a step goes
 *                on from that fragment, so a sample past the ring is sent
 *                whole once over the steps it takes. Any other message of
 *                the session the ring has room for lets the cut one go; one
 *                it has no room for leaves the cut one to go on. The close
 *                offers its Close once. In a build without app-transport
 *                the session's links are the system's sockets, whose room
 *                the system makes: a put waits for it, and a DROP one is
 *                dropped, as in a session the library drives.
 *   a long put   made while a link that came up is still told the session's
 *                declarations, one past a frame, is kept by the library until
 *                the last of them left, and answers Z_OK at once, whichever
 *                its congestion control, in a session the application drives
 *                and in one the library drives; each put made on that link
 *                after it leaves behind it. Its bytes are copied, and the
 *                caller's are not read after the call. It waits then for the
 *                link's room as an answer the link is owed does, until the
 *                peer's host took no byte for wait_before_close
 *                (zext/config.h); one that found none, or whose link ended
 *                first, is counted in messages_lost_every_life
 *                (zext/links.h). z_close sends the puts kept first. A link
 *                keeps 64 of them and 65535 bytes: one past that finds no
 *                room, as above, so a session the application drives refuses
 *                it, and in one the library drives a BLOCK one waits for the
 *                end and a DROP one waits its wait_before_drop and is
 *                counted. One longer than 65535 bytes is never kept: a
 *                session the application drives refuses it, and the put is
 *                to be made again once the link's declarations_synced
 *                (zext/links.h) reads true; one the library drives waits for
 *                the end with it, and counts a DROP one's wait from there. A put
 *                is kept where the sessions take their memory in the system's
 *                pages and send to each link under its own lock; where they
 *                do not, such a put is one its link has no room for.
 *   before the   session holds a transport (a link up, a listener that
 *   transport    listens, or a group joined), a declaration is kept and
 *                declared once a link comes up, and nothing of a write is
 *                sent: a put, a delete or a publisher's put answers
 *                ZEXT_ERR_TRANSPORT_TX_FAILED under send-without-link =
 *                refuse (Z_OK under accept), a get Z_OK with its closure
 *                dropped before it returns, called first with the error
 *                reply "Not linked yet" while a node the session dials was
 *                never linked and is dialled still and nothing of the
 *                session itself answered it, whether or not the session
 *                listens (zext/routing.h, A CUT ANSWER), and a batch
 *                call ZEXT_ERR_TRANSPORT_NOT_AVAILABLE. A client is there again
 *                each time its link is lost, until a dial succeeds, as
 *                zenoh-pico's client is once the loss cleared its
 *                transport; under refuse a declaration made then is refused
 *                too, as its first send fails (under accept it is kept). A
 *                peer is not: from the first link or group
 *                that comes up it holds its transport until its close, as
 *                zenoh-pico's peer does, and with no link left its put
 *                answers Z_OK under either value and reaches no node. So
 *                does one that listens and dials nothing, from its open. A
 *                session that only joins a group takes writes from the step
 *                that sent the group its first JOIN.
 *   closed       every put, delete, get and batch call answers
 *                ZEXT_ERR_SESSION_CLOSED, and so does a put or a delete made
 *                as another thread closes the session, where the close came
 *                before it took its place on a link; one answered 0 is
 *                written before the Close (WHAT A CLOSE SENDS FIRST, at
 *                zext_close). zenoh-pico's z_close leaves its
 *                transport standing, so upstream still sends a put or a
 *                delete made after it and answers Z_OK; this library's
 *                z_close ends the session's links, so it cannot send one
 *                and answers ZEXT_ERR_SESSION_CLOSED instead.
 *   unstepped,   the session reads nothing and sends no keep-alive: a peer
 *                ends it when its lease runs out, and the next step dials
 *                again. Step it at least once per keep-alive interval.
 *
 * Sessions of either drive, and application-driven ones of several drive
 * threads, may open over one transport, in any order: which thread calls the
 * program is each link's own, its session's.
 * @arm(multi-threaded)
 * zp_start_read_task on a session the application drives answers
 * ZEXT_ERR_APP_DRIVEN, and two calls at once, on two threads, are safe: a put
 * made while the drive thread steps is held and written at the next step.
 * @arm-end
 * @arm(single-threaded)
 *
 * WHAT ANOTHER THREAD MAY DO. The library takes one call at a time, as
 * zenoh-pico of the same config.h does, so:
 *   the drive    calls, zext_session_step, z_close, zp_read, zp_spin_once,
 *   calls        zp_send_keep_alive and zp_send_join, are the drive
 *                thread's alone: on any other thread each is refused with
 *                ZEXT_ERR_NOT_DRIVE_THREAD, and from inside a step or a
 *                transport call with ZEXT_ERR_STEP_REENTERED, nothing done.
 *                zp_spin_once has no code to answer with, so it answers
 *                false for a refusal as for a session with no work to do;
 *                a program that must tell them apart steps with
 *                zext_session_step. zp_read and zp_spin_once there are the
 *                step with no bound and no report: they wait for nothing.
 *   any other    call another thread makes once the drive thread's call
 *   call         before it has returned is taken as on the drive thread,
 *                except that nothing of it reaches the program's
 *                transport there: a put's bytes are held and the next step
 *                writes them, a datagram's too, except that one to a group
 *                whose link does not hold it is not sent and is counted in
 *                sends_not_made. Over the system's sockets it is sent as
 *                on the drive thread.
 *   two calls    at once, on two threads, are the caller's breach of the
 *                contract, as they are with zenoh-pico of the same config.h:
 *                the library keeps no thread out.
 * The rule is of calls at once, not of whose they are: the calls may come
 * from one thread and then from another. The making of a handle (*_new) is
 * under it, as is the drop of the string its refusal was told in. A handle whose
 * own clause lets several threads call it is beside the rule for the calls that
 * clause names.
 * @arm-end
 */

/* The session opened from config is driven as drive says. Z_OK;
 * ZEXT_ERR_NULL for a NULL config; Z_EINVAL for a value that is neither;
 * ZEXT_ERR_UNSUPPORTED for ZEXT_DRIVE_APPLICATION from a library that runs
 * every session on a thread of its own. A second call replaces the first.
 * Requires: config-drive alone. Stable. */
#if defined(ZEXT_FEATURE_CONFIG_DRIVE) && ZEXT_FEATURE_CONFIG_DRIVE == 1
ZEXT_API z_result_t ZEXT_CALL zext_config_set_drive(z_loaned_config_t *config,
                                                    zext_drive_t drive);
#endif

/* ================================================ the tasks of a session
 *
 * @arm(multi-threaded)
 * The tasks of a session, run on threads the program makes. The library runs
 * a read task per session ("read"), which reads every link of
 * the session, keeps each lease, dials a lost link again and runs what is
 * due, and, where link-tasks is built, after it the receive task of each
 * path that asks one (zext_config_set_path), named as its path is, then,
 * where the session's lease-beside-read policy is on, its own lease task,
 * named "lease", which sends the keep-alives of every link of the session
 * apart from the reads, then the
 * lease task of each path that asks one, named <path>/lease, and, where
 * link-dispatch is built, the dispatch task of each path that asks one, named
 * <path>/dispatch, which the read task's start and stop start and stop too;
 * a session the
 * application drives runs none. A program
 * that places its threads itself arms the task before it makes the thread,
 * and on that thread runs it until it is told to stop (zp_stop_read_task,
 * z_close, the session's drop), which waits for the run to return; a program
 * that could not make its thread withdraws the arm. Once run has returned the
 * library holds nothing of the thread. Every function answers ZEXT_ERR_NULL
 * for a NULL session or out, Z_EINVAL for an index past the count, and
 * ZEXT_ERR_UNSUPPORTED from a library that runs every session on a thread
 * of its own.
 * Requires (each function): session-step. Stable.
 * @arm-end
 */
#if defined(Z_FEATURE_MULTI_THREAD) && Z_FEATURE_MULTI_THREAD == 1 && \
    defined(ZEXT_FEATURE_SESSION_STEP) && ZEXT_FEATURE_SESSION_STEP == 1

/* How many tasks session runs, in out: its read task, its own lease task where
 * its lease-beside-read policy is on, as it is in a library that carries it
 * where nothing states another, and its paths' receive, lease and dispatch
 * tasks, or 0 when the application drives it. */
ZEXT_API z_result_t ZEXT_CALL zext_session_get_task_count(
    const z_loaned_session_t *session, size_t *out);

/* The name of task index, in out: "read", a static string of the library,
 * "lease", or a path's task's name, held by the session until it is dropped. */
ZEXT_API z_result_t ZEXT_CALL
zext_session_get_task_name(const z_loaned_session_t *session, size_t index,
                           const char **out);

/* Arm task index for a thread the program makes. Z_OK; ZEXT_ERR_APP_DRIVEN
 * for a session the application drives; ZEXT_ERR_READ_TASK_RUNS while the
 * library's read task runs or the task is armed already;
 * ZEXT_ERR_SESSION_CLOSED for a closed session.
 * Called while another thread stops the library's read task, it answers Z_OK
 * and waits for nothing, as that stop may be waiting for the thread that arms:
 * a callback of the task being stopped may still be running when the armed run
 * begins. A program that means them never to run at once arms once the stop has
 * returned. A build with task-deadlines answers ZEXT_ERR_READ_TASK_RUNS until
 * the stop has. */
ZEXT_API z_result_t ZEXT_CALL
zext_session_task_arm(const z_loaned_session_t *session, size_t index);

/* Run armed task index on the calling thread until it is told to stop or the
 * session ends. A session whose open returned before its links
 * (link-activation at-first-run) has them opened by its run, on this thread.
 * Z_OK once the run ended, also for a task stopped before its run began;
 * Z_EINVAL for a task not armed or run already; ZEXT_ERR_SESSION_CLOSED for a
 * session closed before the run began; the code z_open would have answered for
 * one whose links did not come up, which closes it. */
ZEXT_API z_result_t ZEXT_CALL
zext_session_task_run(const z_loaned_session_t *session, size_t index);

/* Withdraw the arm of task index. Z_OK; Z_EINVAL for a task not armed or
 * whose run has begun. */
ZEXT_API z_result_t ZEXT_CALL
zext_session_task_cancel(const z_loaned_session_t *session, size_t index);
#endif

/* The scheduling policy of a task's threads, the policy member of
 * zext_task_attributes_t below, and the bytes of a thread's name with its NUL,
 * the length of its name member. */
typedef uint8_t zext_task_policy_t;
#define ZEXT_TASK_POLICY_SYSTEM ((zext_task_policy_t)0)
#define ZEXT_TASK_POLICY_FIFO ((zext_task_policy_t)1)
#define ZEXT_TASK_POLICY_ROUND_ROBIN ((zext_task_policy_t)2)
#define ZEXT_TASK_NAME_BYTES ((size_t)16) /* the same in this major */

/* Since revision @abi-revision(task-attributes): what a thread the library
 * starts for a task of a session is started with, keyed by the task's index.
 * Sized by the program as zext_link_settings_t is; zero is the host's default
 * for every member.
 * stack_bytes: the bytes of the thread's stack. affinity: the CPUs it may run
 * on, bit n CPU n, those of the thread that starts it with 0; on Linux and
 * Android those that thread may run on, on Windows those of the process's
 * mask, on another host none. priority_stated true:
 * it runs at priority under policy, ZEXT_TASK_POLICY_SYSTEM the host's
 * time-sharing scheduler on its own scale (the thread's nice value on Linux and
 * Android, -20 the highest and 19 the lowest; a SetThreadPriority level on
 * Windows: -15, -2 to 2, 15), ZEXT_TASK_POLICY_FIFO and
 * ZEXT_TASK_POLICY_ROUND_ROBIN POSIX's SCHED_FIFO and SCHED_RR between the
 * host's least and most level, none on Windows; false: at the priority of the
 * thread that starts it, policy and priority then 0.
 * @arm(multi-threaded)
 * start_ms, in a build with task-deadlines: how long a start of the read task
 * waits for each thread it makes to begin, Z_ETIMEDOUT past it, the threads made
 * stopped; stop_ms, in the same build: how long zp_stop_read_task waits for the
 * task's threads to end, Z_ETIMEDOUT past it, the rest of them ending at their
 * next turn and waited for by a later zp_stop_read_task or the close, a start
 * answering ZEXT_ERR_READ_TASK_RUNS until one has. 0 for either: no deadline.
 * Both are the read task's alone: a path's task starts and stops with it.
 * @arm-end
 *
 * name: the name each thread of the
 * task is given, copied by the function: at most ZEXT_TASK_NAME_BYTES - 1 bytes
 * of printable ASCII and a NUL, empty for the library's own. It is shown where
 * the host names a thread (Linux and Android, as the kernel's 16 bytes; Apple's
 * hosts; Windows, as the thread's description) and left out elsewhere, never
 * refused. */
typedef struct zext_task_attributes_t {
  size_t struct_size; /* sizeof this struct, set by the program */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  uint64_t stack_bytes; /* 0: the host's default; of "lease", the library's */
  uint64_t affinity;    /* 0: the starting thread's CPUs */
  int32_t priority;
  uint32_t start_ms;         /* 0: a start waits until each thread begins */
  uint32_t stop_ms;          /* 0: a stop waits until every thread ends */
  char name[ZEXT_TASK_NAME_BYTES]; /* NUL-ended; empty: the library's */
  zext_task_policy_t policy; /* ZEXT_TASK_POLICY_* */
  bool priority_stated;      /* true: priority under policy; false: the
                                starter's */
  uint8_t reserved[2];       /* zero */
} zext_task_attributes_t;

#if defined(Z_FEATURE_MULTI_THREAD) && Z_FEATURE_MULTI_THREAD == 1 && \
    defined(ZEXT_FEATURE_TASK_ATTRIBUTES) && ZEXT_FEATURE_TASK_ATTRIBUTES == 1
/* Since revision @abi-revision(task-attributes): state what task index of
 * session is started on from its next start (zp_start_read_task, an open that
 * starts the task): every thread of the read task, or the thread of a path's
 * task. A task the program runs on a thread of its own (zext_session_task_arm)
 * is the program's to place, so this reaches none.
 * A session whose read task has any of these attributes stated (the deadlines
 * are none) reads with threads of its own, two where its concurrent-reads
 * policy is on and one where it is off: they read its links and run the
 * callbacks of what arrives, but for a path's own tasks. One with none stated
 * shares the process's receiving threads with the other such sessions under
 * that policy. So two sessions may state each otherwise, and neither refuses
 * nor changes the other. A read task that runs keeps what it was started with:
 * zp_stop_read_task, this and zp_start_read_task give its threads what was
 * stated last, and with all zeros the shared threads again. The host may give
 * a thread a larger stack than stated, never a smaller one.
 * What the host does not take
 * is refused, never left unset: here where it can be judged before a thread is
 * made, and by the start otherwise, the task then not running
 * (ZEXT_ERR_UNSUPPORTED for an attribute the host has no form of, Z_EINVAL for
 * a value it does not take, ZEXT_ERR_FAILED_TO_SPAWN_TASK for one refused to
 * the process). Z_OK; ZEXT_ERR_NULL for a NULL session or attributes;
 * Z_EINVAL for an index past the count, a struct_size under the struct's, a
 * malformed member (a name with no NUL or a byte that is not printable ASCII),
 * or a value the host does not take; ZEXT_ERR_UNSUPPORTED for an attribute the
 * host has no form of, reserved bytes set, a deadline in a build without
 * task-deadlines or on a platform that keeps none, and any attributes in a
 * library that runs every session on a thread of its own; Z_EINVAL for a
 * deadline stated of a path's task. A refused call changes nothing.
 * Requires: task-attributes. Stable. */
ZEXT_API z_result_t ZEXT_CALL zext_session_task_set_attributes(
    const z_loaned_session_t *session, size_t index,
    const zext_task_attributes_t *attributes);
#endif

/* ================================================ the rows kept for history caches
 *
 * The rows of a session's queryables kept for history caches (an advanced
 * publisher's cache, a replay publisher's). A build that states
 * MAX_HISTORY_QUERYABLES keeps that many rows at each open, beside
 * MAX_QUERYABLES: a cache's queryable takes one while the session's share of
 * them has one free, and otherwise a row of MAX_QUERYABLES, as every cache's
 * does where none is kept; an application's queryable never takes one. The
 * share is every kept row at the open. This states the share from now on: a
 * lower share keeps the caches declared, and the kept rows it no longer covers
 * stay out of an application's reach. Z_OK; ZEXT_ERR_NULL for a NULL session;
 * Z_EINVAL for a share past the rows kept, nothing changed;
 * ZEXT_ERR_SESSION_CLOSED for a closed session; ZEXT_ERR_UNSUPPORTED from a
 * library that keeps no row for caches.
 * Requires: Z_FEATURE_QUERYABLE. Stable. */
#if defined(Z_FEATURE_QUERYABLE) && Z_FEATURE_QUERYABLE == 1
ZEXT_API z_result_t ZEXT_CALL zext_session_set_history_queryables(
    const z_loaned_session_t *session, size_t share);
#endif

/* ================================================ open and close with declarations
 *
 * One entity of a session opened with its declarations: kind names which
 * member of data it reads, each that kind's moved closure, options (NULL for
 * the kind's defaults) and owned handle as its declare function takes them. A
 * publisher and a token take no closure. Sized by the program as the structs
 * above are: every element of an array states sizeof the struct it was
 * compiled with, the same in every element, which is the step from one element
 * to the next. The struct of each kind and the union of them keep their size
 * in this major: what a kind comes to state besides, and what a later kind
 * states past the union, takes a member at the end of zext_declaration_t. */
typedef struct zext_declaration_subscriber_t {
  z_moved_closure_sample_t *callback;
  const z_subscriber_options_t *options;
  z_owned_subscriber_t *entity;
} zext_declaration_subscriber_t;

/* A queryable's member: its closure, options and owned handle. */
typedef struct zext_declaration_queryable_t {
  z_moved_closure_query_t *callback;
  const z_queryable_options_t *options;
  z_owned_queryable_t *entity;
} zext_declaration_queryable_t;

/* A publisher's member: its options and owned handle. */
typedef struct zext_declaration_publisher_t {
  const z_publisher_options_t *options;
  z_owned_publisher_t *entity;
} zext_declaration_publisher_t;

/* zenoh-pico declares a token's options only in a build with liveliness, so
 * the token's member is declared where they are. */
#if defined(Z_FEATURE_LIVELINESS) && Z_FEATURE_LIVELINESS == 1
typedef struct zext_declaration_token_t {
  const z_liveliness_token_options_t *options;
  z_owned_liveliness_token_t *entity;
} zext_declaration_token_t;
#endif

/* The member of each kind; kind says which one is read. */
typedef union zext_declaration_data_t {
  zext_declaration_subscriber_t subscriber;
  zext_declaration_queryable_t queryable;
  zext_declaration_publisher_t publisher;
#if defined(Z_FEATURE_LIVELINESS) && Z_FEATURE_LIVELINESS == 1
  zext_declaration_token_t token;
#endif
} zext_declaration_data_t;

/* One entity declared with the open: its key expression, its kind's member and
 * its kind. 48 bytes on a 64-bit target and 24 on a 32-bit one, with no
 * padding. */
typedef struct zext_declaration_t {
  size_t struct_size;
  const z_loaned_keyexpr_t *keyexpr;
  zext_declaration_data_t data;
  zext_declaration_kind_t kind;         /* ZEXT_DECLARE_*: the member read */
  uint8_t reserved[sizeof(size_t) - 1]; /* zero */
} zext_declaration_t;

/* When zext_open opens the session's links (zext_open_options_t's start). */
typedef uint8_t zext_open_start_t;
#define ZEXT_OPEN_START_NOW ((zext_open_start_t)0)   /* with the open, as z_open */
#define ZEXT_OPEN_START_LATER ((zext_open_start_t)1) /* at zext_session_start */

/* What zext_open adds to z_open, sized by the program:
 * declarations, an array of count elements, are declared into the session
 * before any of its links is opened; start says when the links open. */
typedef struct zext_open_options_t {
  size_t struct_size;
  zext_declaration_t *declarations;
  size_t count;
  zext_open_start_t start;              /* ZEXT_OPEN_START_* */
  uint8_t reserved[sizeof(size_t) - 1]; /* zero */
} zext_open_options_t;

/* What a step of zext_close that fails does (zext_close_options_t's
 * on_failure). */
typedef uint8_t zext_close_failure_t;
#define ZEXT_CLOSE_CONTINUE ((zext_close_failure_t)0)  /* every step, then the close */
#define ZEXT_CLOSE_KEEP_OPEN ((zext_close_failure_t)1) /* stop, the session open */
/* closing first; stop, the session left closing (session-state). Defined in
   every build, so a program compiles by one value; a build without
   session-state refuses it with Z_EINVAL, nothing undeclared or closed.
   Since revision @abi-revision(session-state) */
#define ZEXT_CLOSE_STAY_CLOSING ((zext_close_failure_t)2)

/* What zext_close does with a get or a query the session still owes its
 * program (zext_close_options_t's pending). */
typedef uint8_t zext_close_pending_t;
#define ZEXT_CLOSE_PENDING_END ((zext_close_pending_t)0)    /* ended, as z_close */
#define ZEXT_CLOSE_PENDING_REFUSE ((zext_close_pending_t)1) /* the close refused */
/* refused while the program keeps a query, a get ended; with
   ZEXT_CLOSE_STAY_CLOSING and a timeout_ms other than 0 alone. Defined in
   every build, as ZEXT_CLOSE_STAY_CLOSING is, and refused as it is by a build
   without session-state. Since revision
   @abi-revision(close-waits-for-threads) */
#define ZEXT_CLOSE_PENDING_REFUSE_KEPT ((zext_close_pending_t)2)

/* The timeout_ms of a close that waits for the session's threads and
 * callbacks for as long as they take. Defined in every build: a timeout_ms
 * is read only with ZEXT_CLOSE_STAY_CLOSING, so a build without
 * session-state refuses it with Z_EINVAL as any other timeout_ms. Since
 * revision @abi-revision(close-waits-for-threads). */
#define ZEXT_CLOSE_WAIT_FOREVER ((uint32_t)0xFFFFFFFFu)

/* Where what a close left stands. */
typedef uint8_t zext_close_report_state_t;
/* nothing told: the session is not closed, or the call was refused where no
   close of it is taken */
#define ZEXT_CLOSE_REPORT_NONE ((zext_close_report_state_t)0)
/* closed, and a link of it is let go of later: a zext_close after that tells */
#define ZEXT_CLOSE_REPORT_PENDING ((zext_close_report_state_t)1)
/* the close is over: the numbers are its own */
#define ZEXT_CLOSE_REPORT_OVER ((zext_close_report_state_t)2)

/* What a close left behind (zext_close, WHAT A CLOSE SENDS FIRST), which
 * zext_close writes where its options name one. The numbers are 0 with every
 * state but ZEXT_CLOSE_REPORT_OVER. A message is counted once for each link it
 * was for. Since revision @abi-revision(close-tells-what-it-left). */
typedef struct zext_close_report_t {
  size_t struct_size;
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  uint64_t messages_never_left;    /* answered 0, and lost */
  uint64_t bytes_never_left;       /* their bytes */
  uint64_t bytes_unacknowledged;   /* left, and not known to have arrived */
  zext_close_report_state_t state; /* ZEXT_CLOSE_REPORT_* */
  bool unacknowledged_untold; /* the system counts none of it for some link */
  uint8_t reserved[6];        /* zero */
} zext_close_report_t;

/* What zext_close adds to z_close, sized by the program: the entities of
 * declarations, an array of count elements, are undeclared before the
 * session is closed; the close says in report what it left behind; on_failure
 * and pending say what a failed step and what is still pending do, and
 * timeout_ms how long a close under ZEXT_CLOSE_STAY_CLOSING waits for the
 * session's threads and the callbacks in flight, 0 for the close that waits as
 * z_close does. timeout_ms does not bound the sends of the undeclarations and of the CLOSE message, which the
 * session's queue settings bound as any other. */
typedef struct zext_close_options_t {
  size_t struct_size;
  zext_declaration_t *declarations;
  size_t count;
  zext_close_report_t *report; /* NULL for none. Since revision
                                  @abi-revision(close-tells-what-it-left) */
  uint32_t timeout_ms; /* milliseconds */
  zext_close_failure_t on_failure;
  zext_close_pending_t pending;
  uint8_t reserved[2]; /* zero */
} zext_close_options_t;

#if defined(ZEXT_FEATURE_OPEN_DECLARED) && ZEXT_FEATURE_OPEN_DECLARED == 1
/* Fill options with the defaults: no declaration. Written no further than
 * its struct_size, which is kept; nothing for NULL or a struct_size short of
 * the base.
 * Requires: open-declared. Stable. */
ZEXT_API void ZEXT_CALL zext_open_options_default(zext_open_options_t *options);
ZEXT_API void ZEXT_CALL
zext_close_options_default(zext_close_options_t *options);

/* z_open, with every entity of ext's declarations declared into the session
 * before any of its links is opened, so each link's first telling of the
 * session's declarations carries the whole set; each element's entity is
 * written when the open succeeds. ext NULL, or a count of 0, is z_open. A step
 * that fails undoes every step before it, the last first, and the session is
 * not opened: every entity is left null, every callback dropped, the config
 * consumed, and the answer is the failed step's (z_open's, or the kind's
 * declare function's). Before anything is taken, the config consumed:
 * Z_EINVAL for an ext whose struct_size is short of the base;
 * ZEXT_ERR_UNSUPPORTED for a longer one with a byte set past this library's;
 * ZEXT_ERR_NULL for a NULL session, a NULL array of a count, a NULL keyexpr or
 * entity, or no callback for a subscriber or a queryable; Z_EINVAL for an
 * element's struct_size short of the base or not the same in every element,
 * or a kind no ZEXT_DECLARE_* names; ZEXT_ERR_UNSUPPORTED for a reserved byte
 * or a byte past this library's element set, for a kind this build does not
 * declare, and from a library that takes no declarations at the open. An array refused for its sizes is left as it
 * was. Z_EINVAL, the config consumed and every callback dropped, for a start
 * no ZEXT_OPEN_START_* names. With ZEXT_OPEN_START_LATER the session is
 * prepared: made, its memory taken and its array declared, with no link opened, no socket bound
 * and no read task started; every declare function works on it, nothing is
 * sent, and zext_session_start starts it. A put, a delete, a publisher's put
 * or delete and a get on it before its start are refused
 * ZEXT_ERR_SESSION_NOT_STARTED with nothing sent, then or later: what the call
 * moves in is consumed, as on every path, a get's callback dropped. A close
 * of a prepared session closes it with nothing sent.
 * Requires: open-declared. Stable. */
ZEXT_API z_result_t ZEXT_CALL zext_open(z_owned_session_t *session,
                                        z_moved_config_t *config,
                                        const z_open_options_t *options,
                                        const zext_open_options_t *ext);

/* Start a session zext_open left prepared (ZEXT_OPEN_START_LATER): its links
 * opened on the calling thread as z_open would have opened them, each link's
 * first telling of the session's declarations carrying all of them, or,
 * under link-activation at-first-run, handed on to the first step made of it.
 * Z_OK; ZEXT_ERR_NULL for a NULL session; Z_EINVAL for one not prepared or
 * started already, nothing changed; ZEXT_ERR_SESSION_CLOSED for a closed one;
 * for links refused, the code z_open answers them with, the session closed.
 * @arm(multi-threaded)
 * It then starts the read task the open's options asked for: for one that did
 * not start, zp_start_read_task's code, the links open. Until it returns, a
 * read task asked of the session (zp_start_read_task, zext_session_task_run) is
 * refused ZEXT_ERR_SESSION_NOT_STARTED, an armed task staying armed.
 * @arm-end
 * Since revision @abi-revision(open-start-later).
 * Requires: open-declared. Stable. */
ZEXT_API z_result_t ZEXT_CALL
zext_session_start(const z_loaned_session_t *session);

/* z_close, after the entities of ext's declarations are undeclared, the last
 * first, each through its kind's undeclare function (its entity left null
 * whatever it answers; a null entity is passed over). With
 * ZEXT_CLOSE_CONTINUE every step is made; the answer is the first step's that
 * was not Z_OK. With ZEXT_CLOSE_KEEP_OPEN the first such step stops the
 * close: the elements before it stay declared, the session stays open, and
 * the answer is that step's; a later call with the same array passes over the
 * entities left null and goes on. With ZEXT_CLOSE_STAY_CLOSING
 * (session-state) the session is marked closing (ZEXT_SESSION_CLOSING) once
 * the array is read, before anything else, and a failed step, or what
 * ZEXT_CLOSE_PENDING_REFUSE finds still owed, stops the close as under
 * ZEXT_CLOSE_KEEP_OPEN with the session left closing: a declaration or a get
 * on it is refused as on a closed session, what it declared is served and
 * what it asked goes on, so a later call closes it. With
 * ZEXT_CLOSE_PENDING_REFUSE a session
 * that still has a get waiting for its end, or a query waiting for its Final
 * (held by the program or not yet sent), is not closed and the answer is
 * ZEXT_ERR_CLOSE_PENDING: read before the first step, nothing undone; and
 * again at the close, under the hold every get begins in, so a get begun
 * between is never ended by the close (the steps made, the session open).
 * With ZEXT_CLOSE_STAY_CLOSING and a timeout_ms other than 0
 * (close-keep-closing) the close also waits for the session's threads under
 * one deadline before the first step: the first call that finds nothing to
 * refuse it sets the deadline, timeout_ms from then on the session's clock,
 * which every later call shares whatever its timeout_ms says; it has the
 * session's threads end, so no read task is armed or started and no query
 * kept (z_query_clone) from there on, while a callback already begun, or one
 * the threads begin before they end, still runs and a query kept before is
 * still answered; and it waits until the deadline for the threads, the
 * callbacks in flight on any thread and a start under way. Then it undeclares
 * the entities and closes the session. ZEXT_ERR_SESSION_CLOSING where the
 * deadline passed first: the session stays closing with what it holds, and a
 * later call with the same array goes on, looking once where the deadline has
 * passed. Refused with nothing done: ZEXT_ERR_BUSY from a callback of the
 * session's own, and while another call of the close is under way on another
 * thread (it waits for none). Refused with the session left closing and no
 * deadline set: ZEXT_ERR_CLOSE_PENDING where pending refuses it,
 * ZEXT_CLOSE_PENDING_REFUSE_KEPT refusing for a query the program keeps
 * alone. The deadline bounds no send of the close's own. A timeout_ms other
 * than 0 and ZEXT_CLOSE_PENDING_REFUSE_KEPT require close-keep-closing:
 * ZEXT_ERR_UNSUPPORTED in a build without it, nothing undeclared or closed.
 * ext NULL, or a count of 0 with no member set, is z_close. This close,
 * z_close and z_session_drop return once every drop of a closure of the
 * session is over, one that runs on another thread too, except when called
 * from inside such a drop. So the caller must hold no lock that a drop waits
 * for. A thread that is inside a function of the library, this one among them,
 * must not be ended from outside (pthread_cancel, TerminateThread): a session
 * may then neither close nor be dropped.
 * WHAT A CLOSE SENDS FIRST. All that was answered 0 (a put, a reply, a
 * declaration) is written before the Close. A put or a delete another thread
 * makes as the close runs is answered 0 where it came first, and is then one of
 * these; where the close came first it is sent to nobody and answers
 * ZEXT_ERR_SESSION_CLOSED, or, where another link had taken it already,
 * ZEXT_ERR_TRANSPORT_TX_FAILED with the outcome ZEXT_SEND_PARTIAL
 * (zext/publication.h). The whole close waits for that
 * room for the limit LINK_CLOSE_LINGER_US at most (10 seconds by default),
 * over what the session holds and what its links were handed alike, and less
 * where the peer says nothing for its lease or the link ends. That wait is not
 * a put's own, transport/link/tx/queue/congestion_control/block/
 * wait_before_close, which has no part in a close. What is left then is said in
 * the library's log, in one line of level WARN for the whole close, and the
 * code is the same. The line tells three things apart:
 *   never left              the messages, and their bytes, that never left this
 *                           end, however the wait ended: they are lost. The
 *                           line says that the close of their session ended
 *                           first, and no bytes where none could be counted (a
 *                           declaration its link was never handed).
 *   were not acknowledged   the bytes the link's stream took and the peer's
 *                           host had not acknowledged before the link closed,
 *                           at that limit or where the peer ended the link or
 *                           fell silent first: whether they reach it is not
 *                           known. A put answered 0 just as its peer ended the
 *                           link is counted here. Where the system counts none,
 *                           the line says of a peer that lives that nothing
 *                           tells, and says nothing of one that ended.
 *   did acknowledge         what that host did acknowledge, which the peer's
 *                           program may not have read. It is said with the one
 *                           before it alone: no number tells it, and where a
 *                           host acknowledged every byte no line is said of its
 *                           peer, though its program may be reading still.
 * WHAT A CLOSE LEFT. The report of ext, where it names one, tells the numbers
 * of that line: what never left and what was not acknowledged. A message whose
 * link another send of the program's held as the close was made below it is
 * counted, its bytes are not. A message cut for want of room in the middle of
 * its fragments was lost then, and is in neither number. It is written
 * whatever the answer once the members of ext are taken, and not on a refusal
 * of one of them: with ZEXT_CLOSE_REPORT_OVER where the close is over, all its
 * numbers 0 where nothing was left and no line was said; with
 * ZEXT_CLOSE_REPORT_NONE where the session is not closed. The session keeps
 * the numbers until it is dropped, so a further zext_close of a closed session
 * tells them again, and one after a z_close tells what that one left. That a
 * message arrived is known by an answer of the peer's alone.
 * ZEXT_CLOSE_REPORT_PENDING is a close's that returned before its last link
 * was let go of: one made in a callback of the session's, whose links go after
 * that callback returned, or one a thread stopped inside a call of the session
 * outlasted. It is said too where such a thread keeps the numbers from being
 * read; a further zext_close tells them once it went on.
 * @arm(single-threaded)
 * So may one made while another session of the program is open be: the reads of
 * that session let go of its links.
 * @arm-end
 * HOW LONG A CLOSE TAKES. A put another thread is waiting in as the close begins
 * is a part of what it waits for: it ends within the same limit and answers
 * ZEXT_ERR_SESSION_CLOSED where no link took it. A thread the system stopped
 * inside a call of the session is waited for no longer than that: the close
 * returns, and that thread closes what it held as it goes on. Its put answers
 * ZEXT_ERR_SESSION_CLOSED where it had not come to a link yet. One that had is
 * written, and answers 0: the peer hears it, or a line of its own then says
 * that it never left or was not acknowledged. z_session_drop waits for that
 * thread, as the session's memory is in its hands. So does the undeclaration of
 * each element of ext's array, as that entity's own undeclare function does.
 * ZEXT_CLOSE_PENDING_REFUSE answers ZEXT_ERR_CLOSE_PENDING where such a thread
 * kept what is owed from being read for the whole limit. A callback of the program's
 * that runs still, or that a thread is about to make, is waited for to its end,
 * whatever the limit. Beside a peer that dialled in
 * and does not end the stream by itself (a zenoh-pico in mode peer), a close
 * takes the whole limit even where the peer has read everything: the
 * close-confirm policy (zext_config_set_policy, "close-confirm") is "wait"
 * unless stated. With "query" the peer is asked, and the close returns as soon
 * as it answered; zext/config.h states which peers can be asked. A peer whose
 * link carried none of the program's messages is not waited for.
 * ZEXT_ERR_NULL for a NULL session or a NULL array of a count; Z_EINVAL for an
 * ext or a report whose struct_size is short of the base,
 * a member no ZEXT_CLOSE_* of the build reads (in a build
 * without session-state, ZEXT_CLOSE_STAY_CLOSING and
 * ZEXT_CLOSE_PENDING_REFUSE_KEPT among them), a
 * timeout_ms or a ZEXT_CLOSE_PENDING_REFUSE_KEPT with another on_failure than
 * ZEXT_CLOSE_STAY_CLOSING, a ZEXT_CLOSE_PENDING_REFUSE_KEPT with a timeout_ms
 * of 0, or an array whose sizes zext_open refuses; ZEXT_ERR_UNSUPPORTED for a
 * reserved byte set, for an ext or an element longer than this library's
 * with a byte set past it, and for a report in a build without link-facts;
 * nothing undeclared or closed on these.
 * Requires: open-declared. Stable. */
ZEXT_API z_result_t ZEXT_CALL zext_close(z_loaned_session_t *session,
                                         const z_close_options_t *options,
                                         const zext_close_options_t *ext);
#endif

/* ================================================ a session opened from a table
 *
 * zext_open_from opens one from the constant bytes zext/open_table.h describes,
 * with what one device brings handed beside them. */

/* One value the config leaves to the device: the text that stands in place of
 * ${device:NAME} wherever a value of the config's keys (Z_CONFIG_*) says it, a
 * locator and what follows its '#' among them. NAME is 1 to 64 letters, digits,
 * '-', '_' and '.'. A private key, a pre-shared key and a password are always
 * brought so: a config that states one makes no table. len bytes at data, no
 * NUL counted. Two pointers and a length, and stays so, as an array of values
 * the program allocates is strided by it: a value that needs more is a new
 * type. */
typedef struct zext_open_value_t {
  const char *name;
  const char *data;
  size_t len;
} zext_open_value_t;

struct zext_loaned_transport_t;
struct zext_loaned_time_base_t;
struct zext_loaned_entropy_t;

/* What one device brings to the open. Sized by the program as the structs above
 * are. ZEXT_OPEN_DEVICE_INIT brings nothing: the id is made, and the system's
 * sockets, clock and random bytes and the build's memory serve. */
typedef struct zext_open_device_t {
  size_t struct_size;
  const z_id_t *zid; /* the session's id, in place of the table's; or NULL */
  /* The open takes a reference of its own of each of the three. */
  const struct zext_loaned_transport_t *transport;
  const struct zext_loaned_time_base_t *time_base;
  const struct zext_loaned_entropy_t *entropy;
  void *region; /* the memory the session lies in, as
                   zext_config_set_session_region takes it, or NULL */
  size_t region_len;
  const zext_open_value_t *values; /* value_count of them, in any order */
  size_t value_count;
  uint8_t owned_address[16]; /* the node's own address, in place of the table's */
  uint8_t owned_address_len; /* 0: none, 4: IPv4, 16: IPv6 */
  uint8_t reserved[sizeof(size_t) - 1]; /* zero */
} zext_open_device_t;

/* A device that brings nothing, its size stated. */
#if SIZE_MAX == 0xFFFFFFFFu
#define ZEXT_OPEN_DEVICE_INIT                                             \
  {sizeof(zext_open_device_t), 0, NULL, NULL, NULL, NULL, NULL, 0, NULL, \
   0, {0}, 0, {0}}
#else
#define ZEXT_OPEN_DEVICE_INIT                                          \
  {sizeof(zext_open_device_t), NULL, NULL, NULL, NULL, NULL, 0, NULL, \
   0, {0}, 0, {0}}
#endif

/* zext_open, on what the table of len bytes at table states in place of a
 * config. len is the program's own count of the bytes it holds, sizeof of its
 * array: no byte past it is read, and a table that says another length is cut
 * short or is none, and is refused. device may be NULL, which is
 * ZEXT_OPEN_DEVICE_INIT; options and ext are zext_open's, and what zext_open
 * says of them holds here.
 *
 * WHAT LIVES HOW LONG. The table stays readable and unchanged until the session
 * is dropped. device, its values and what they point to are read during the call
 * alone: the open copies what it keeps, and the program may wipe them once it
 * returned.
 *
 * ZEXT_ERR_NULL for a NULL session or table, or a value with no name or data.
 * ZEXT_ERR_UNSUPPORTED for a table whose table_format is not the one this library
 * reads, for one bound to another build, for one that states what this library
 * does not have, the log naming it, for a reserved byte set in table or device,
 * for a member of device this library has no use for, and for a 16-byte
 * owned_address in a library that derives no id from one. Z_EINVAL for a table
 * that is not at a multiple of 4 (bytes read from a file are copied to one that
 * is), for bytes that are no table, a table_size other than len among them, a
 * device whose struct_size is short of the base, or a length of owned_address
 * other than 0, 4 and 16. ZEXT_ERR_CONFIG_INVALID_VALUE for a
 * value the table names and device does not bring, one it does not name and one
 * brought twice, the log naming it, and for a table that asks a transport and is
 * handed none. Every other answer is zext_open's for the config the table was
 * made of. Nothing is taken by a refused open but what zext_open takes of one.
 * Since revision @abi-revision(open-table).
 * Requires: open-table. Stable. */
#if defined(ZEXT_FEATURE_OPEN_TABLE) && ZEXT_FEATURE_OPEN_TABLE == 1
ZEXT_API z_result_t ZEXT_CALL zext_open_from(
    z_owned_session_t *session, const zext_open_table_t *table, size_t len,
    const zext_open_device_t *device, const z_open_options_t *options,
    const zext_open_options_t *ext);
#endif

/* ================================================ an open that returns before its links
 *
 * Under link-activation at-open, the default, z_open returns once the session's
 * links are up, or with why they are not. Under at-first-run it refuses at once
 * what it can judge without a link (a malformed config, a refused policy, no
 * memory, no endpoint at all) and returns with nothing bound, joined or dialled.
 * The first step made of the session begins its links and the steps after it
 * complete them, whoever makes them. Under dials-at-first-run z_open binds the
 * listeners and joins the groups, refused as at-open refuses them, and leaves
 * the dials alone to that step: what follows is then said of the dials.
 * A client or a peer that states neither Z_CONFIG_CONNECT_TIMEOUT_KEY nor
 * Z_CONFIG_CONNECT_EXIT_ON_FAILURE_KEY dials without end under both, so it may
 * be started before the node it dials. A Z_CONFIG_CONNECT_TIMEOUT_KEY stated is
 * each endpoint's at its first dial, as under at-open: past it a client, or a
 * peer that states Z_CONFIG_CONNECT_EXIT_ON_FAILURE_KEY true, that reached none
 * closes, and another peer dials on, each endpoint given that time again at
 * each dial, as one dialled after a loss is; one of 0 dials each endpoint once.
 * @arm(multi-threaded)
 * The library's read task makes them on its thread, zext_session_task_run on
 * the program's, or, for a session no task reads, zext_session_step.
 * @arm-end
 * @arm(single-threaded)
 * No task reads a session: zp_read, zp_spin_once, zp_send_keep_alive,
 * zp_send_join and zext_session_step make them.
 * @arm-end
 * A session never stepped sends nothing and fails nothing, and the time its
 * config gives its connection is counted from the first step. A put, a
 * declaration and a get are no steps. Before its first link a declaration is
 * kept and told by that link. Before the session holds a transport, which one
 * that listens does from its open ("before the transport", above), a put or a
 * delete is sent nowhere and kept nowhere, answered as send-without-link says,
 * and a batch call answers ZEXT_ERR_TRANSPORT_NOT_AVAILABLE. A get, a querier's
 * too, that has no link to ask is answered by no node and its closure dropped
 * before it returns, unless a queryable of the session itself keeps its query,
 * whether or not the session holds a transport: called once before that with
 * the error reply "Not linked yet" where no queryable of the session answered
 * it and a node the session dials is ahead of it (zext/routing.h, A CUT
 * ANSWER), and by the drop alone once every endpoint was linked once or is
 * given up, or where get-tells-cut-short is off. A close lets the dial go. Where the links do
 * not come up the session is closed: z_session_is_closed answers true, and the
 * step that found it, as each after it, the code z_open would have answered,
 * which zext_session_get_state tells too. */

/* ================================================ where a session is in its life
 *
 * Upstream reads only whether a session is closed (z_session_is_closed).
 * These read the phase before the open of a session zext_open left prepared,
 * the closing one of a close that waits or that zext_close stopped, and whether
 * the session still owes its program a get's end or a query's Final. */
typedef uint8_t zext_session_phase_t;
#define ZEXT_SESSION_PREPARED ((zext_session_phase_t)1) /* made by zext_open
                                                           under
                                                           ZEXT_OPEN_START_LATER,
                                                           not started */
#define ZEXT_SESSION_STARTING ((zext_session_phase_t)2) /* started, its links
                                                           not opened yet: a
                                                           start under way, or
                                                           its steps open them */
#define ZEXT_SESSION_OPEN ((zext_session_phase_t)3)
#define ZEXT_SESSION_CLOSING ((zext_session_phase_t)4) /* a close begun: a
                                                          declaration or a get
                                                          refused, the rest
                                                          served */
#define ZEXT_SESSION_CLOSED ((zext_session_phase_t)5)

/* Where a session is in its life, sized by the program, struct_size first:
 * 16 bytes on a 64-bit target, 8 on a 32-bit one. busy is true while the session owes its program a
 * get's end or a query's Final (what ZEXT_CLOSE_PENDING_REFUSE waits for),
 * false otherwise and for a closed session. open_failure is why the links of a session whose open
 * returned before them did not come up, which closed it: the code z_open would
 * have answered, 0 for none failed and for a session whose open or start
 * answered itself. */
typedef struct zext_session_state_t {
  size_t struct_size;
  zext_session_phase_t phase; /* ZEXT_SESSION_* */
  bool busy;
  z_result_t open_failure;
  uint8_t reserved[sizeof(size_t) - 3]; /* zero */
} zext_session_state_t;

#if defined(ZEXT_FEATURE_SESSION_STATE) && ZEXT_FEATURE_SESSION_STATE == 1
/* Where session is in its life, written to out no further than its
 * struct_size, with no callback. Z_OK, a closed session read as
 * ZEXT_SESSION_CLOSED, and one whose close still waits for what the session's
 * threads run as ZEXT_SESSION_CLOSING, though z_session_is_closed answers true
 * from the call of the close. ZEXT_SESSION_CLOSED does not say that no callback
 * runs: the context of a closure is the program's to free once the closure's
 * drop has been called, or once a close made outside every callback has
 * returned. ZEXT_ERR_NULL for a NULL session or out; Z_EINVAL for a struct_size
 * short of the base. out is written only with Z_OK.
 * Since revision @abi-revision(session-state).
 * Requires: session-state. Stable. */
ZEXT_API z_result_t ZEXT_CALL
zext_session_get_state(const z_loaned_session_t *session,
                       zext_session_state_t *out);
#endif

/* ================================================ pointer types of the functions */

typedef z_result_t (ZEXT_CALL *zext_pfn_session_step_t)(
    const z_loaned_session_t *session, uint32_t timeout_ms,
    zext_session_step_report_t *report);
typedef z_result_t (ZEXT_CALL *zext_pfn_config_set_drive_t)(
    z_loaned_config_t *config, zext_drive_t drive);
typedef z_result_t (ZEXT_CALL *zext_pfn_session_get_task_count_t)(
    const z_loaned_session_t *session, size_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_session_get_task_name_t)(
    const z_loaned_session_t *session, size_t index, const char **out);
typedef z_result_t (ZEXT_CALL *zext_pfn_session_task_arm_t)(
    const z_loaned_session_t *session, size_t index);
typedef z_result_t (ZEXT_CALL *zext_pfn_session_task_run_t)(
    const z_loaned_session_t *session, size_t index);
typedef z_result_t (ZEXT_CALL *zext_pfn_session_task_cancel_t)(
    const z_loaned_session_t *session, size_t index);
typedef z_result_t (ZEXT_CALL *zext_pfn_session_set_history_queryables_t)(
    const z_loaned_session_t *session, size_t share);
typedef void (ZEXT_CALL *zext_pfn_open_options_default_t)(
    zext_open_options_t *options);
typedef void (ZEXT_CALL *zext_pfn_close_options_default_t)(
    zext_close_options_t *options);
typedef z_result_t (ZEXT_CALL *zext_pfn_open_t)(
    z_owned_session_t *session, z_moved_config_t *config,
    const z_open_options_t *options, const zext_open_options_t *ext);
/* Since revision @abi-revision(open-table). */
typedef z_result_t (ZEXT_CALL *zext_pfn_open_from_t)(
    z_owned_session_t *session, const zext_open_table_t *table, size_t len,
    const zext_open_device_t *device, const z_open_options_t *options,
    const zext_open_options_t *ext);
typedef z_result_t (ZEXT_CALL *zext_pfn_close_t)(
    z_loaned_session_t *session, const z_close_options_t *options,
    const zext_close_options_t *ext);
typedef z_result_t (ZEXT_CALL *zext_pfn_session_start_t)(
    const z_loaned_session_t *session);
typedef z_result_t (ZEXT_CALL *zext_pfn_session_get_state_t)(
    const z_loaned_session_t *session, zext_session_state_t *out);

#ifdef __cplusplus
}
#endif

#endif /* INCLUDE_ZEXT_SESSION_H */
