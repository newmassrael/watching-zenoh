// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
// One OPERATION of the zenoh-pico C API, done a stated number of times spread evenly over a stated time,
// for the instructions one operation costs (scripts/pico-compare.sh opprofile). The same source is built
// once against zenoh-pico and once against libwz_capi_pico, so the two counts are of the libraries.
//
//   op_probe -o OP -m peer (-e ENDPOINT | -l ENDPOINT) [-n COUNT] [-t SECONDS] [-w SECONDS] [-s SIZE]
//            [-k KEY] [-d SECONDS] [-a START|-] [-g MS] [-r SECONDS] [-b PUTS] [-u PORT] [-T NAME]
//
// OP is one of
//   put          a publisher's put of SIZE bytes (the publisher declared once, before the count);
//   put-batched  the same put in the session's batch window, which -b PUTS (required, and refused with any
//                other OP) sizes: zp_batch_start before the first put of every PUTS and zp_batch_stop after
//                the last of them or of the count, so a put's figure is one that joins the frame the window
//                holds open, with its share of the window's start and of the stop that sends it;
//   adv-put      the put of an advanced publisher whose cache is on and holds ADV_CACHE_DEPTH samples, so past
//                the first of them a put keeps its sample and lets the oldest go, beside the send. A library
//                that does not export the advanced publisher refuses it, and has the other OPs all the same;
//   get          a get and the wait for its final notification (the replies are counted);
//   declare-sub  a subscriber declared and undeclared;
//   declare-pub  a publisher declared and undeclared;
//   declare-qbl  a queryable declared and undeclared;
//   open         a configuration made, a session opened to ENDPOINT and, once its read task came to its first wait,
//                closed (THE READER AT REST, below);
//   none         nothing: the loop alone, whose cost the others carry too;
//   step         one turn of a session with nothing to read (THE STEP, below);
//   put-step     a put and one such turn after it;
//   pair-put, pair-steps  a put and two turns of a session whose peer is a second session of this program, over a
//                stream and a time the program keeps in memory (node_pair.h); the two do the same, and the one who
//                counts collects inside the put or inside the turns. -P names the session profile both open under;
//   declare-recv no loop: the declarations the session is told, COUNT of them (see below);
//   queryable    no count: a queryable on KEY that answers each query with SIZE bytes, for -d SECONDS.
// Every OP but open opens one session first and waits -w SECONDS (1) for the peer's
// declarations before the count (declare-recv and queryable do not wait); a key is KEY (thr, which count_sub
// listens on).
//
// A get begins its count only once the queryable's declaration has reached the session: a querier on KEY
// is declared beside the gets, and the count waits until its matching status (the write filter both
// libraries keep for a querier) says that a queryable matches, told by a listener and not polled, up to
// -r SECONDS (60). Without that fact a get could be asked of a session that knows no queryable yet. The
// querier asks nothing and is undeclared once it has told it, before the count, which it takes no part in.
// With -a -, every other OP but open and declare-recv is ready only once the peer's subscriber on KEY has reached the session
// in the same way: a put's own publisher, or for the others a publisher declared for the purpose and
// undeclared after, waits for its matching status (bench_api.h, bench_wait_matching) up to -r SECONDS, so
// no declaration of the peer lands in the count and no put goes to a session that knows no subscriber. On a
// multicast group, whose members the default build's write filter never learns, it waits for a member's
// JOIN heard instead, and so does a get there: a get goes to every member of the group, known for a queryable or
// not. A group's queryable says it heard a member of it, the querier, as count_sub does (bench_api.h,
// bench_await_member): the queryable takes no query of a member whose JOIN it did not hear.
//
// declare-recv measures what a session does with a declaration it is told, the side of a declaration the others
// do not reach: its peer (count_sub -N 0 -D COUNT) declares COUNT subscribers on KEY at START, each undeclared at
// once, and then one on KEY/done that it keeps (count_sub.c). The program is ready once a publisher on KEY/done is
// declared with a matching listener and no subscriber matches it yet; from START it waits, up to SECONDS, for the
// listener's call, which comes once the session has read the last declaration and so every one before it on the
// link, and then sleeps to the end of SECONDS as the paced operations do, so that two runs of different counts
// take the same time. done= is COUNT once the call came (0 and failed=COUNT when it did not), and read_ms= how
// long after START it came. It needs -a, and over TCP -u PORT, the port of the relay it is connected through
// (get_relay.c, which holds the declarations until they are all there and writes them at once): from START the program
// waits until the relay says it holds them and until the session's read task is at rest, opens the window the
// harness counts (bench_window.h), has the relay write them, and closes it once the read task, the listener called,
// is at rest again. On a multicast group the peer spreads the declarations over SECONDS and
// ends them with a put on KEY/done (count_sub.c): the program is ready once it declared a subscriber on that key
// beside the publisher and heard a member, the peer, and the call it waits for is the subscriber's. A group promises
// no delivery, so that call says the peer is done and not that every declaration came, which the one who counts
// them says (pico-compare.sh, THE DECLARATIONS).
//
// THE READER AT REST. A session's read task is a thread of the library's own, and how far it came by the time the
// program goes on is how the host ran the two: an open's session was closed before that task's first turn in some opens
// and after it in others, which is thousands of instructions. A wait between them would be the clock's, so the program
// goes on by an event: poll(2) and select(2), which the libraries wait for their links in, are this file's own, and one
// that a thread of the library enters while the program expects it is told to the program before it waits. A link that
// is read by recv(2) alone, a group's or a client's in zenoh-pico, has no such event, and an open there closes at
// once. An open whose read task came to no wait in REST_S seconds is a failed one (first_error=-1000).
//
// THE ANSWERS OF A HANDSHAKE. The peer's answer to each message of an open lay in the socket before the program's
// thread looked for it in some opens and came after it in others, and a library that looks before it waits went round
// once more in the second: two runs of one library read 2.18 and 2.44 waits an open. So while the program's thread is
// in the open of an operation, and on the one connection it began there:
//   * connect(2) of a socket that does not block returns, with EINPROGRESS, once the connection is made or refused;
//   * recv(2) of a caller that does not block finds nothing until the thread waited for that answer, and then reads it;
//   * poll(2) that waits for its input returns once the answer is there, however long it was to wait for, and one that
//     only looks (a time of 0) finds no input before such a wait.
// Each answer then costs the open one look that finds nothing, one wait and one read, whatever the host did, as over
// a network, where an answer is never there at once. A read that blocks, zenoh-pico's in its handshake, is one call
// either way and passes. The read task is no thread of this rule: nothing the peer sends is held from it, and heard=
// says how many reads of it brought something in all the opens, 0 of a peer that declares nothing.
//
// The count is spread over -t SECONDS (10): operation i starts at i * SECONDS / COUNT (for put-batched every
// put of a window at its first put's start, the puts of a window following one another as a program that
// batches makes them), and after the last the program sleeps to the end of SECONDS, so two runs of different
// counts take the same time and what a session does by the clock (its lease, its keep-alives) is the same in
// both. The waits sleep: a spin would be counted as instructions. Two runs under callgrind then differ by
// the operations alone. An operation that starts a slot or more late (a put of put-batched past its window's
// slots) is counted in late=; the operations after it catch up, so a late one moves when the session's clock
// work falls between the operations and not how much of it the run does. What does move it is a count that ends a slot or more past SECONDS: overrun_us= says by how
// much, 0 for a count that ended within that, which kept the time of both runs equal. A COUNT of 0 does
// no operation and keeps the same time: the idle run.
//
// With -a START (an instant on CLOCK_MONOTONIC, in nanoseconds; scripts/host-bench/bench_window.h) the
// count begins at START instead of after -w: the session is opened at once, a put's publisher declared,
// and the program waits until START, so that a receiver given the same instant counts the same window;
// one that is not ready by then says so and exits 1. With -a - the instant is not known at the start:
// the program gets ready (its session open, a put's publisher declared, a get's queryable known, a
// queryable declared), says so and reads the instant from its standard input (bench_window.h, the start
// on readiness), so that the one who starts it gives the instant once every process is ready, and no
// time set in advance can run out under a slow host. -g MS keeps the session open MS past the end of
// SECONDS, so that it outlasts the receiver's window. The queryable with -a counts a window: it calls
// bench_window_open() at START less -g MS and bench_window_close() at START + SECONDS plus -g MS, and
// in_window= says how many queries it answered between the two. With -a - it then keeps its session until
// a second line on its standard input (or the input's end), which the one who started it writes once the
// querier has ended (bench_window.h says why a line). The last line is
//
//   op_probe op=<OP> done=<operations that returned 0> failed=<that did not> late=<n> replies=<n>
//            overrun_us=<how far past SECONDS the count ended, 0 within a slot>
//            [first_error=<the code of the first that failed>] [heard=<of open: the reads of a read task that
//            brought something>] [peers_at_end=<the peers the session lists after the count>] [open_lead_ms=<how long before START the session was open, with -a>]
//
// or, for queryable, op_probe op=queryable answered=<queries answered> refused=<replies the library
// refused> [in_window=<n>, with -a].
//
// Every other way out says why on standard output before it exits 1: a refusal, with the library's code;
// a wait that ran out; the start instant missed or not given; and a stop by SIGTERM (the harness's
// timeout), with what the program was doing and how many operations it had begun.
//
// The wait of a get and the counters use POSIX threads and C11 atomics, not the library's own mutex and
// condition variable, so the library under test pays for neither. Of a library of one thread
// (Z_FEATURE_MULTI_THREAD 0), which has no task that reads its link, it does none, put, put-batched, step and
// put-step alone: every other OP waits for what such a task would read. The program then reads the link itself: it steps its
// session once a second of its waits and of the count (STEP_NS), at the slots of the operations, so that a run
// of more operations takes as many steps as one of fewer and their difference holds none. step and put-step take
// no such step: theirs are the operations.
//
// THE STEP. A program that steps its session pays for each turn whether or not something came, beside what it sends.
// The turn waits for input STEP_WAIT_MS, and a run holds far more of them than of the read wait a session has unless
// told, so -e states that wait as its endpoint's tout. On a library of one thread it is zp_spin_once. One of threads
// has no such call: its read task is stopped once the peer's subscriber was heard, and the turn is wz's
// zext_session_step, so the program is built over zext.h for it (BENCH_ZEXT) and refuses the two OPs otherwise.
//
// -T NAME (BENCH_PROGRAM_TRANSPORT only): the session's links go over the program's transport, program_transport.h,
// under NAME, as the peer's do. An OP that opens a session an operation has none to give it and refuses it.
#define _GNU_SOURCE
#include <arpa/inet.h>
#include <errno.h>
#include <fcntl.h>
#include <netinet/in.h>
#include <poll.h>
#include <pthread.h>
#include <signal.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/eventfd.h>
#include <sys/ioctl.h>
#include <sys/select.h>
#include <sys/socket.h>
#include <sys/syscall.h>
#include <time.h>
#include <unistd.h>

#include "bench_api.h"
#include "bench_window.h"
#ifdef BENCH_ZEXT
#include "zext.h"
#endif
#ifdef BENCH_PROGRAM_TRANSPORT
#include "node_pair.h"
#include "program_transport.h"
#endif

#if Z_FEATURE_PUBLICATION == 1 && Z_FEATURE_SUBSCRIPTION == 1 && Z_FEATURE_QUERY == 1 && Z_FEATURE_QUERYABLE == 1 && Z_FEATURE_MATCHING == 1

static const char *mode = "peer";
static const char *connect_to = NULL;
static const char *listen_on = NULL;
static const char *keyexpr = "thr";
static const char *transport_name = NULL;
static size_t size = 8;

static z_owned_session_t session;
static z_view_keyexpr_t key;
static z_owned_publisher_t publisher;
#if defined(Z_FEATURE_UNSTABLE_API) && Z_FEATURE_ADVANCED_PUBLICATION == 1
#define HAS_ADVANCED 1
#define ADV_CACHE_DEPTH 10
// The headers say what zenoh-pico's build has, and a wz library is built with or without the advanced publisher
// over the same headers: weak, so that one without it links, and adv-put alone is refused (main).
#pragma weak ze_advanced_publisher_options_default
#pragma weak ze_declare_advanced_publisher
#pragma weak ze_advanced_publisher_put
#pragma weak ze_advanced_publisher_loan
#pragma weak ze_advanced_publisher_move
#pragma weak ze_advanced_publisher_drop
static ze_owned_advanced_publisher_t adv_publisher;
#endif
static z_owned_subscriber_t last_sub;
static z_owned_querier_t querier;
static z_owned_bytes_t payload;
static uint8_t *reply_data;

static pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t final_seen = PTHREAD_COND_INITIALIZER;
// Waited on with a deadline, so its clock is the monotonic one (main sets it before any wait).
static pthread_cond_t match_seen;
static int final_done;
static int matched;
static int ended;
static _Atomic unsigned long replies;
static _Atomic unsigned long answered;
static _Atomic unsigned long refused;

// Where the program stands, for the line a SIGTERM leaves: the harness's timeout is the one way out the
// program does not choose, and its line names what the program was waiting for.
enum phase {
    PHASE_OPENING,
    PHASE_DECLARING,
    PHASE_AWAITING_QUERYABLE,
    PHASE_AWAITING_SUBSCRIBER,
    PHASE_AWAITING_START,
    PHASE_COUNTING,
    PHASE_HOLDING,
    PHASE_SERVING,
    PHASE_AWAITING_END_LINE,
    PHASE_RECEIVING,
};
static const char *const PHASE_TEXT[] = {
    "opening the session",
    "declaring its entities",
    "waiting for the queryable's declaration",
    "waiting for the subscriber's declaration",
    "waiting for the start instant",
    "doing the operations",
    "keeping the session past the span",
    "answering queries",
    "waiting for its end line on standard input",
    "waiting for the end of the peer's declarations",
};
static volatile sig_atomic_t phase = PHASE_OPENING;
static _Atomic unsigned long begun;

static void put_text(char *line, size_t room, size_t *n, const char *text) {
    while (*text != '\0' && *n < room) line[(*n)++] = *text++;
}

static void put_number(char *line, size_t room, size_t *n, unsigned long value) {
    char digits[24];
    size_t at = sizeof digits;
    do {
        digits[--at] = (char)('0' + value % 10);
        value /= 10;
    } while (value != 0);
    while (at < sizeof digits && *n < room) line[(*n)++] = digits[at++];
}

// Async-signal-safe: the line is put together by hand and written with write(2), then _exit(2).
static void on_term(int signo) {
    char line[160];
    size_t n = 0;
    put_text(line, sizeof line, &n, "op_probe: stopped by signal ");
    put_number(line, sizeof line, &n, (unsigned long)signo);
    put_text(line, sizeof line, &n, " while ");
    put_text(line, sizeof line, &n, PHASE_TEXT[phase]);
    put_text(line, sizeof line, &n, ", operations begun ");
    put_number(line, sizeof line, &n, atomic_load_explicit(&begun, memory_order_relaxed));
    put_text(line, sizeof line, &n, "\n");
    (void)!write(STDOUT_FILENO, line, n);
    _exit(1);
}

static int make_config(z_owned_config_t *config) {
    z_config_default(config);
    if (BENCH_CONFIG_INSERT(*config, Z_CONFIG_MODE_KEY, mode) < 0 ||
        (connect_to != NULL && BENCH_CONFIG_INSERT(*config, Z_CONFIG_CONNECT_KEY, connect_to) < 0) ||
        (listen_on != NULL && BENCH_CONFIG_INSERT(*config, Z_CONFIG_LISTEN_KEY, listen_on) < 0)) {
        z_drop(z_move(*config));
        return -1;
    }
#ifdef BENCH_PROGRAM_TRANSPORT
    if (transport_name != NULL && pt_attach(config, transport_name, PT_ROLE_LINKS) != 0) {
        z_drop(z_move(*config));
        return -1;
    }
#endif
    return 0;
}

static void free_with_context(void *ptr, void *context) {
    (void)context;
    z_free(ptr);
}

static void on_sample(z_loaned_sample_t *sample, void *context) {
    (void)sample;
    (void)context;
}

static void on_query_ignored(z_loaned_query_t *query, void *context) {
    (void)query;
    (void)context;
}

static void on_query(z_loaned_query_t *query, void *context) {
    (void)context;
    z_owned_bytes_t reply;
    if (z_bytes_copy_from_buf(&reply, reply_data, size) < 0 ||
        z_query_reply(query, z_query_keyexpr(query), z_move(reply), NULL) != 0) {
        atomic_fetch_add_explicit(&refused, 1, memory_order_relaxed);
        return;
    }
    atomic_fetch_add_explicit(&answered, 1, memory_order_relaxed);
}

static void on_reply(z_loaned_reply_t *reply, void *context) {
    (void)context;
    if (z_reply_is_ok(reply)) atomic_fetch_add_explicit(&replies, 1, memory_order_relaxed);
}

static void on_reply_final(void *context) {
    (void)context;
    pthread_mutex_lock(&lock);
    final_done = 1;
    pthread_cond_signal(&final_seen);
    pthread_mutex_unlock(&lock);
}

// The read task at rest (see the header): where it is told, whether the program expects it, and the program's thread,
// whose own waits are not the read task's.
#define REST_S 10
#define NO_REST (-1000)
static int rests = -1;
static _Atomic int expected;
static _Atomic int told_in_window;
static pthread_t program;

static void comes_to_rest(void) {
    if (!atomic_load_explicit(&expected, memory_order_acquire) || pthread_equal(pthread_self(), program)) return;
    atomic_store_explicit(&expected, 0, memory_order_relaxed);
    const uint64_t one = 1;
    (void)!write(rests, &one, sizeof one);
}

// The handshake of an open (see the header): whether the program's thread is in one, the connection it began there,
// whether it waited for the answer it has not read yet, and the reads of another thread that brought something.
#define NO_LINK (-1)
static _Atomic int opening;
static int link_opened = NO_LINK;
static int waited;
static _Atomic unsigned long heard;

static int in_handshake(void) {
    return atomic_load_explicit(&opening, memory_order_relaxed) && pthread_equal(pthread_self(), program);
}

// Waits until fd has one of events, or REST_S seconds.
static void await_link(int fd, short events) {
    struct pollfd link = {fd, events, 0};
    const struct timespec most = {REST_S, 0};
    (void)ppoll(&link, 1, &most, NULL);
}

int connect(int fd, const struct sockaddr *to, socklen_t length) {
    int rc = (int)syscall(SYS_connect, fd, to, length);
    if (!in_handshake()) return rc;
    link_opened = fd;
    waited = 0;
    if ((fcntl(fd, F_GETFL) & O_NONBLOCK) == 0 || (rc != 0 && errno != EINPROGRESS)) return rc;
    await_link(fd, POLLOUT);
    errno = EINPROGRESS;
    return -1;
}

ssize_t recv(int fd, void *room, size_t length, int flags) {
    const int held = in_handshake() && fd == link_opened && (flags & MSG_DONTWAIT) != 0;
    if (held && !waited) {
        errno = EAGAIN;
        return -1;
    }
    const ssize_t got = recvfrom(fd, room, length, flags, NULL, NULL);
    if (held) {
        // What one read left of an answer is read on with no wait of its own.
        const int why = errno;
        int left = 0;
        waited = ioctl(fd, FIONREAD, &left) == 0 && left > 0;
        errno = why;
    } else if (got > 0 && !pthread_equal(pthread_self(), program)) {
        atomic_fetch_add_explicit(&heard, 1, memory_order_relaxed);
    }
    return got;
}

int poll(struct pollfd *fds, nfds_t count, int timeout_ms) {
    comes_to_rest();
    struct pollfd *unseen = NULL;
    if (in_handshake() && !waited) {
        for (nfds_t i = 0; i < count; i++) {
            if (fds[i].fd != link_opened || (fds[i].events & POLLIN) == 0) continue;
            if (timeout_ms == 0) {
                unseen = &fds[i];
                unseen->events &= (short)~POLLIN;
            } else {
                await_link(link_opened, POLLIN);
                waited = 1;
            }
            break;
        }
    }
    const struct timespec most = {timeout_ms / 1000, (long)(timeout_ms % 1000) * 1000000L};
    const int found = ppoll(fds, count, timeout_ms < 0 ? NULL : &most, NULL);
    if (unseen != NULL) unseen->events |= POLLIN;
    return found;
}

int select(int count, fd_set *restrict reads, fd_set *restrict writes, fd_set *restrict fails,
           struct timeval *restrict timeout) {
    comes_to_rest();
    struct timespec most = {0, 0};
    if (timeout != NULL) {
        most.tv_sec = timeout->tv_sec;
        most.tv_nsec = timeout->tv_usec * 1000L;
    }
    return pselect(count, reads, writes, fails, timeout != NULL ? &most : NULL, NULL);
}

static void expect_rest(void) { atomic_store_explicit(&expected, 1, memory_order_release); }

// The rest that was expected: 0, or NO_REST when it did not come in bound_s. One wait and one read whether it came
// before this or not, so that the program executes the same either way.
static int await_rest(unsigned bound_s) {
    struct pollfd told = {rests, POLLIN, 0};
    const struct timespec most = {(time_t)bound_s, 0};
    uint64_t times;
    return ppoll(&told, 1, &most, NULL) == 1 && read(rests, &times, sizeof times) == sizeof times ? 0 : NO_REST;
}

static void on_matching(const z_matching_status_t *status, void *context) {
    (void)context;
    if (!status->matching) return;
    if (atomic_load_explicit(&told_in_window, memory_order_relaxed)) expect_rest();
    pthread_mutex_lock(&lock);
    matched = 1;
    pthread_cond_signal(&match_seen);
    pthread_mutex_unlock(&lock);
}

// The put that ends a group peer's declarations (declare-recv).
static void on_last_put(z_loaned_sample_t *sample, void *context) {
    (void)sample;
    (void)context;
    pthread_mutex_lock(&lock);
    ended = 1;
    pthread_cond_signal(&match_seen);
    pthread_mutex_unlock(&lock);
}

// Each operation answers the library's code: 0 when it was done, the code of its refusal otherwise.
static int op_none(void) { return 0; }

static int op_put(void) {
    z_owned_bytes_t p;
    z_bytes_clone(&p, z_loan(payload));
    return z_publisher_put(z_loan(publisher), z_move(p), NULL);
}

// The caching publisher of adv-put declared: 0, or 1 with the reason printed.
static int declare_adv_publisher(void) {
#ifdef HAS_ADVANCED
    if (ze_declare_advanced_publisher != NULL) {
        ze_advanced_publisher_options_t options;
        ze_advanced_publisher_options_default(&options);
        options.cache.is_enabled = true;
        options.cache.max_samples = ADV_CACHE_DEPTH;
        const z_result_t rc = ze_declare_advanced_publisher(z_loan(session), &adv_publisher, z_loan(key), &options);
        if (rc == 0) return 0;
        printf("op_probe: unable to declare the advanced publisher (%d)\n", (int)rc);
        return 1;
    }
#endif
    printf("op_probe: this library is built without the advanced publisher, so adv-put has none\n");
    return 1;
}

static int op_adv_put(void) {
#ifdef HAS_ADVANCED
    z_owned_bytes_t p;
    z_bytes_clone(&p, z_loan(payload));
    return ze_advanced_publisher_put(z_loan(adv_publisher), z_move(p), NULL);
#else
    return -1;
#endif
}

// put-batched's operation i (see the header). Its code is the first refusal of the window's start, the put
// and the window's stop.
static int put_in_window(unsigned long i, unsigned long count, unsigned long window) {
#if Z_FEATURE_BATCHING == 1
    int rc = 0;
    if (i % window == 0) rc = zp_batch_start(z_loan(session));
    const int put = op_put();
    if (rc == 0) rc = put;
    if (i % window == window - 1 || i + 1 == count) {
        const int stop = zp_batch_stop(z_loan(session));
        if (rc == 0) rc = stop;
    }
    return rc;
#else
    (void)i;
    (void)count;
    (void)window;
    return -1;
#endif
}

static int op_get(void) {
    z_owned_closure_reply_t callback;
    z_closure(&callback, on_reply, on_reply_final, NULL);
    z_get_options_t options;
    z_get_options_default(&options);
    pthread_mutex_lock(&lock);
    final_done = 0;
    pthread_mutex_unlock(&lock);
    const z_result_t rc = z_get(z_loan(session), z_loan(key), "", z_move(callback), &options);
    if (rc < 0) return rc;
    pthread_mutex_lock(&lock);
    while (!final_done) pthread_cond_wait(&final_seen, &lock);
    pthread_mutex_unlock(&lock);
    return 0;
}

static int op_declare_sub(void) {
    z_owned_closure_sample_t callback;
    z_closure(&callback, on_sample, NULL, NULL);
    z_owned_subscriber_t sub;
    const z_result_t rc = z_declare_subscriber(z_loan(session), &sub, z_loan(key), z_move(callback), NULL);
    if (rc < 0) return rc;
    return z_undeclare_subscriber(z_move(sub));
}

static int op_declare_pub(void) {
    z_publisher_options_t options;
    z_publisher_options_default(&options);
    z_owned_publisher_t pub;
    const z_result_t rc = z_declare_publisher(z_loan(session), &pub, z_loan(key), &options);
    if (rc < 0) return rc;
    return z_undeclare_publisher(z_move(pub));
}

static int op_declare_qbl(void) {
    z_owned_closure_query_t callback;
    z_closure(&callback, on_query_ignored, NULL, NULL);
    z_owned_queryable_t queryable;
    const z_result_t rc = z_declare_queryable(z_loan(session), &queryable, z_loan(key), z_move(callback), NULL);
    if (rc < 0) return rc;
    return z_undeclare_queryable(z_move(queryable));
}

// Whether the session's read task waits in poll or select (see the header).
static int tells_rest;

// The two parts of an open the program's thread executes, each a function of its own that op_open alone calls, once an
// open: what callgrind counted of the call of one is what that part cost (scripts/lib/opcount_waits.py, PARTS).
__attribute__((noinline)) static int opens_session(z_owned_session_t *opened) {
    z_owned_config_t config;
    if (make_config(&config) < 0) return -1;
    link_opened = NO_LINK;
    if (tells_rest) {
        expect_rest();
        atomic_store_explicit(&opening, 1, memory_order_relaxed);
    }
    const z_result_t rc = z_open(opened, z_move(config), NULL);
    atomic_store_explicit(&opening, 0, memory_order_relaxed);
    return rc;
}

__attribute__((noinline)) static void closes_session(z_owned_session_t *opened) {
    z_drop(z_move(*opened));
    // No tail call, which would leave the close to its caller.
    __asm__ volatile("");
}

static int op_open(void) {
    z_owned_session_t opened;
    const int rc = opens_session(&opened);
    if (rc < 0) return rc;
    const int rested = tells_rest ? await_rest(REST_S) : 0;
    closes_session(&opened);
    return rested;
}

// How often a library of one thread is stepped (see the header): well inside the lease, and rarely, since a step
// may wait on a quiet link for input.
#define STEP_NS 1000000000ULL

// What a step of the operations step and put-step waits for input, in milliseconds (THE STEP), and the same as the
// endpoint states it.
#define STEP_WAIT_MS 1
#define STEP_WAIT_TOUT "#tout=1"

// Whether the library reads its links on a task of its own; one of one thread reads them in the program's steps.
#if Z_FEATURE_MULTI_THREAD == 1
#define PROGRAM_STEPS 0
#else
#define PROGRAM_STEPS 1
#endif

// Whether the program has a call that steps its session (THE STEP).
#if PROGRAM_STEPS || (defined(BENCH_ZEXT) && defined(ZEXT_FEATURE_SESSION_STEP) && ZEXT_FEATURE_SESSION_STEP == 1)
#define HAS_STEP 1
#else
#define HAS_STEP 0
#endif

static int op_step(void) {
#if PROGRAM_STEPS
    return zp_spin_once(z_loan(session)) ? 0 : -1;
#elif HAS_STEP
    return zext_session_step(z_loan(session), STEP_WAIT_MS, NULL);
#else
    return -1;
#endif
}

static int op_put_step(void) {
    const int put = op_put();
    const int step = op_step();
    return put != 0 ? put : step;
}

// The session handed to the program to step: a library of threads stops its read task.
static int take_the_steps(void) {
#if Z_FEATURE_MULTI_THREAD == 1
    return zp_stop_read_task(z_loan_mut(session));
#else
    return 0;
#endif
}

static const struct {
    const char *name;
    int (*run)(void);
} OPS[] = {
    {"none", op_none},
    {"step", op_step},
    {"put-step", op_put_step},
    {"put", op_put},
    {"put-batched", op_put},
    {"adv-put", op_adv_put},
    {"get", op_get},
    {"declare-sub", op_declare_sub},
    {"declare-pub", op_declare_pub},
    {"declare-qbl", op_declare_qbl},
    {"open", op_open},
};

static int usage(void) {
    fprintf(stderr,
            "usage: op_probe -o OP -m peer (-e ENDPOINT | -l ENDPOINT) [-n COUNT] [-t SECONDS] [-w SECONDS] "
            "[-s SIZE] [-k KEY] [-d SECONDS] [-a START|-] [-g MS] [-r SECONDS] [-b PUTS] [-u PORT] [-T NAME] [-P PROFILE]\n");
    return 2;
}

static void step_session(void) {
#if PROGRAM_STEPS
    (void)zp_spin_once(z_loan(session));
#endif
}

// Waits until an instant while the session works: a sleep, and on a library of one thread a step a second.
static void work_until_ns(uint64_t until_ns) {
#if PROGRAM_STEPS
    for (uint64_t next = bench_now_ns() + STEP_NS; next < until_ns; next += STEP_NS) {
        bench_sleep_until_ns(next);
        step_session();
    }
#endif
    bench_sleep_until_ns(until_ns);
}

static uint64_t ms_since(uint64_t then_ns) { return (bench_now_ns() - then_ns) / 1000000ULL; }

// The queryable's declaration known to the session, as a querier on KEY tells it (see the header): 0 once
// it matches, -1, with the reason printed, when the querier was refused or no queryable matched in
// bound_s seconds. The current status is read after the listener is declared, because a queryable that
// already matched changes no status and calls the listener no more.
static int await_queryable(unsigned bound_s) {
    z_querier_options_t options;
    z_querier_options_default(&options);
    z_result_t rc = z_declare_querier(z_loan(session), &querier, z_loan(key), &options);
    if (rc < 0) {
        printf("op_probe: unable to declare the querier that waits for the queryable (%d)\n", (int)rc);
        return -1;
    }
    z_owned_closure_matching_status_t callback;
    z_closure_matching_status(&callback, on_matching, NULL, NULL);
    rc = z_querier_declare_background_matching_listener(z_querier_loan(&querier),
                                                        z_closure_matching_status_move(&callback));
    if (rc < 0) {
        printf("op_probe: unable to declare the querier's matching listener (%d)\n", (int)rc);
        return -1;
    }
    z_matching_status_t status;
    rc = z_querier_get_matching_status(z_querier_loan(&querier), &status);
    if (rc < 0) {
        printf("op_probe: unable to read the querier's matching status (%d)\n", (int)rc);
        return -1;
    }
    const uint64_t deadline_ns = bench_now_ns() + (uint64_t)bound_s * 1000000000ULL;
    const struct timespec deadline = {(time_t)(deadline_ns / 1000000000ULL), (long)(deadline_ns % 1000000000ULL)};
    pthread_mutex_lock(&lock);
    if (status.matching) matched = 1;
    int waited = 0;
    while (!matched && waited != ETIMEDOUT) waited = pthread_cond_timedwait(&match_seen, &lock, &deadline);
    const int known = matched;
    pthread_mutex_unlock(&lock);
    if (!known) {
        printf("op_probe: no queryable on %s matched the querier in %u s\n", keyexpr, bound_s);
        return -1;
    }
    return 0;
}

// The peer's subscriber known to the session (see the header): 0 once the put's publisher, or one declared
// for the purpose and undeclared after, matches, or on a multicast group once a member was heard (bench_api.h);
// -1, with the reason printed, when none did in bound_s.
static int await_subscriber(int puts, unsigned bound_s) {
    const int on_group = bench_endpoint_is_group(connect_to) || bench_endpoint_is_group(listen_on);
    int found;
    if (puts) {
        found = bench_wait_matching(z_loan(session), z_loan(publisher), bound_s, on_group);
    } else {
        z_publisher_options_t options;
        z_publisher_options_default(&options);
        z_owned_publisher_t watcher;
        const z_result_t rc = z_declare_publisher(z_loan(session), &watcher, z_loan(key), &options);
        if (rc < 0) {
            printf("op_probe: unable to declare the publisher that waits for the subscriber (%d)\n", (int)rc);
            return -1;
        }
        found = bench_wait_matching(z_loan(session), z_loan(watcher), bound_s, on_group);
        z_drop(z_move(watcher));
    }
    if (found == BENCH_MATCHED || found == BENCH_MEMBER_HEARD) return 0;
    if (found == BENCH_LISTENER_REFUSED) {
        printf("op_probe: the publisher's matching listener was refused\n");
    } else if (on_group) {
        printf("op_probe: no member of the group on %s was heard in %u s\n", keyexpr, bound_s);
    } else {
        printf("op_probe: no subscriber on %s matched the publisher in %u s\n", keyexpr, bound_s);
    }
    return -1;
}

// A member of the group heard, the process at the other end: 0, or -1 with the reason printed when none was in
// bound_s.
static int await_member(unsigned bound_s) {
    if (bench_wait_members(z_loan(session), bound_s, 1)) return 0;
    printf("op_probe: no member of the group was heard in %u s\n", bound_s);
    return -1;
}

// The queryable: answers for -d SECONDS from its declaration, and with -a counts the window around START.
static int serve(unsigned listen_s, uint64_t start_ns, int start_on_input, unsigned seconds, unsigned margin_ms,
                 int on_group, uint64_t begin_ns) {
    reply_data = (uint8_t *)malloc(size);
    if (reply_data == NULL) {
        printf("op_probe: no memory for a reply of %zu bytes\n", size);
        return 1;
    }
    memset(reply_data, 1, size);
    phase = PHASE_DECLARING;
    z_owned_closure_query_t callback;
    z_closure(&callback, on_query, NULL, NULL);
    z_owned_queryable_t queryable;
    const z_result_t rc = z_declare_queryable(z_loan(session), &queryable, z_loan(key), z_move(callback), NULL);
    if (rc < 0) {
        printf("op_probe: unable to declare the queryable (%d)\n", (int)rc);
        return 1;
    }
    const uint64_t listen_end = bench_now_ns() + (uint64_t)listen_s * 1000000000ULL;
    if (start_on_input) {
        printf("op_probe: the queryable declared %llu ms after the start of the program\n",
               (unsigned long long)ms_since(begin_ns));
        phase = PHASE_AWAITING_START;
        bench_say_ready("op_probe", begin_ns);
        if (on_group) bench_await_member("op_probe", z_loan(session), begin_ns);
        start_ns = bench_read_start("op_probe", NULL);
        if (start_ns == 0) return 1;
    }
    phase = PHASE_SERVING;
    if (start_ns == 0) {
        bench_sleep_until_ns(listen_end);
        printf("op_probe op=queryable answered=%lu refused=%lu\n",
               atomic_load_explicit(&answered, memory_order_relaxed),
               atomic_load_explicit(&refused, memory_order_relaxed));
    } else {
        const uint64_t margin_ns = (uint64_t)margin_ms * 1000000ULL;
        const uint64_t open_ns = start_ns - margin_ns;
        const uint64_t close_ns = start_ns + (uint64_t)seconds * 1000000000ULL + margin_ns;
        const uint64_t now = bench_now_ns();
        if (now >= open_ns) {
            printf("op_probe: the start instant came %llu ms after the queryable's window was to open\n",
                   (unsigned long long)((now - open_ns) / 1000000ULL));
            return 1;
        }
        bench_sleep_until_ns(open_ns);
        const unsigned long before = atomic_load_explicit(&answered, memory_order_relaxed);
        bench_window_open();
        bench_sleep_until_ns(close_ns);
        bench_window_close();
        const unsigned long in_window = atomic_load_explicit(&answered, memory_order_relaxed) - before;
        if (start_on_input) {
            phase = PHASE_AWAITING_END_LINE;
            bench_await_end_line();
        } else if (listen_end > close_ns) {
            bench_sleep_until_ns(listen_end);
        }
        printf("op_probe op=queryable answered=%lu refused=%lu in_window=%lu\n",
               atomic_load_explicit(&answered, memory_order_relaxed),
               atomic_load_explicit(&refused, memory_order_relaxed), in_window);
    }
    fflush(stdout);
    z_undeclare_queryable(z_move(queryable));
    z_drop(z_move(session));
    free(reply_data);
    return 0;
}

// The declarations the relay on port holds, taken inside the window: 0 once the last of them was told and the read task
// is at rest again, or -1 with the reason printed.
static int take_told(uint16_t port, unsigned seconds) {
    const struct sockaddr_in relay = {
        .sin_family = AF_INET, .sin_port = htons(port), .sin_addr = {htonl(INADDR_LOOPBACK)}};
    const struct timeval bound = {(time_t)seconds, 0};
    char byte;
    const int link = socket(AF_INET, SOCK_STREAM, 0);
    int rc = -1;
    if (link < 0 || setsockopt(link, SOL_SOCKET, SO_RCVTIMEO, &bound, sizeof bound) < 0 ||
        connect(link, (const struct sockaddr *)&relay, sizeof relay) < 0 || read(link, &byte, 1) != 1) {
        printf("op_probe: the relay on port %u did not say it holds the declarations: %s\n", (unsigned)port,
               strerror(errno));
        if (link >= 0) close(link);
        return -1;
    }
    expect_rest();
    if (await_rest(REST_S) != 0) {
        printf("op_probe: the session's read task came to no wait in %d s\n", REST_S);
    } else {
        atomic_store_explicit(&told_in_window, 1, memory_order_relaxed);
        bench_window_open();
        const ssize_t asked = write(link, &byte, 1);
        rc = asked == 1 ? await_rest(seconds) : -1;
        bench_window_close();
        if (rc != 0) printf("op_probe: the declarations the relay wrote did not end\n");
    }
    close(link);
    return rc == 0 ? 0 : -1;
}

// declare-recv (see the header): ready once the publisher on KEY/done and its matching listener are declared and
// nothing matches it, on a group with the subscriber beside it declared and the peer heard too, then the wait from
// START for what ends the peer's declarations.
static int receive(unsigned long count, uint64_t start_ns, int start_on_input, unsigned seconds, unsigned margin_ms,
                   unsigned ready_s, int on_group, uint16_t relay, uint64_t begin_ns) {
    char last[256];
    z_view_keyexpr_t last_key;
    if (snprintf(last, sizeof last, "%s/done", keyexpr) >= (int)sizeof last ||
        z_view_keyexpr_from_str(&last_key, last) < 0) {
        printf("op_probe: %s/done is not a key expression of at most %zu bytes\n", keyexpr, sizeof last - 1);
        return 1;
    }
    z_publisher_options_t options;
    z_publisher_options_default(&options);
    z_result_t rc = z_declare_publisher(z_loan(session), &publisher, z_loan(last_key), &options);
    if (rc < 0) {
        printf("op_probe: unable to declare the publisher on %s (%d)\n", last, (int)rc);
        return 1;
    }
    z_owned_closure_matching_status_t callback;
    z_closure_matching_status(&callback, on_matching, NULL, NULL);
    rc = z_publisher_declare_background_matching_listener(z_loan(publisher),
                                                          z_closure_matching_status_move(&callback));
    if (rc < 0) {
        printf("op_probe: unable to declare the matching listener of the publisher on %s (%d)\n", last, (int)rc);
        return 1;
    }
    z_matching_status_t status;
    rc = z_publisher_get_matching_status(z_loan(publisher), &status);
    if (rc < 0) {
        printf("op_probe: unable to read the matching status of the publisher on %s (%d)\n", last, (int)rc);
        return 1;
    }
    pthread_mutex_lock(&lock);
    const int early = matched || status.matching;
    pthread_mutex_unlock(&lock);
    // On a group the status ends nothing, and a library may count every member as one to write to.
    if (early && !on_group) {
        printf("op_probe: a subscriber on %s matched before the start, so the burst it ends is not the one counted\n",
               last);
        return 1;
    }
    if (on_group) {
        z_owned_closure_sample_t ending;
        z_closure(&ending, on_last_put, NULL, NULL);
        rc = z_declare_subscriber(z_loan(session), &last_sub, z_loan(last_key), z_move(ending), NULL);
        if (rc < 0) {
            printf("op_probe: unable to declare the subscriber on %s (%d)\n", last, (int)rc);
            return 1;
        }
        if (await_member(ready_s) < 0) return 1;
    }
    if (start_on_input) {
        phase = PHASE_AWAITING_START;
        start_ns = bench_await_start("op_probe", begin_ns);
        if (start_ns == 0) return 1;
    }
    const uint64_t ready = bench_now_ns();
    if (ready >= start_ns) {
        printf("op_probe: ready %llu ms after the start instant, %llu ms after the start of the program\n",
               (unsigned long long)((ready - start_ns) / 1000000ULL), (unsigned long long)ms_since(begin_ns));
        return 1;
    }
    bench_sleep_until_ns(start_ns);
    phase = PHASE_RECEIVING;
    const uint64_t end_ns = start_ns + (uint64_t)seconds * 1000000000ULL;
    const struct timespec deadline = {(time_t)(end_ns / 1000000000ULL), (long)(end_ns % 1000000000ULL)};
    int seen;
    if (on_group) {
        pthread_mutex_lock(&lock);
        int waited = 0;
        while (!ended && waited != ETIMEDOUT) waited = pthread_cond_timedwait(&match_seen, &lock, &deadline);
        seen = ended;
        pthread_mutex_unlock(&lock);
    } else {
        seen = take_told(relay, seconds) == 0;
    }
    const uint64_t seen_ns = bench_now_ns();
    bench_sleep_until_ns(end_ns);
    phase = PHASE_HOLDING;
    printf("op_probe op=declare-recv done=%lu failed=%lu late=0 replies=0 read_ms=%llu\n", seen ? count : 0UL,
           seen ? 0UL : count, seen ? (unsigned long long)((seen_ns - start_ns) / 1000000ULL) : 0ULL);
    fflush(stdout);
    bench_sleep_until_ns(end_ns + (uint64_t)margin_ms * 1000000ULL);
    if (on_group) z_drop(z_move(last_sub));
    z_drop(z_move(publisher));
    z_drop(z_move(session));
    return 0;
}

int main(int argc, char **argv) {
    const uint64_t begin_ns = bench_now_ns();
    const char *op = NULL;
    unsigned long count = 1000;
    unsigned seconds = 10;
    unsigned settle = 1;
    unsigned listen_s = 10;
    unsigned ready_s = 60;
    uint64_t start_ns = 0;
    int start_on_input = 0;
    unsigned margin_ms = 0;
    unsigned long window = 0;
    unsigned long relay = 0;
    const char *profile = NULL;
    int opt;
    while ((opt = getopt(argc, argv, "o:m:e:l:n:t:w:s:k:d:a:g:r:b:u:T:P:")) != -1) {
        switch (opt) {
            case 'o':
                op = optarg;
                break;
            case 'm':
                mode = optarg;
                break;
            case 'e':
                connect_to = optarg;
                break;
            case 'l':
                listen_on = optarg;
                break;
            case 'n':
                count = strtoul(optarg, NULL, 10);
                break;
            case 't':
                seconds = (unsigned)strtoul(optarg, NULL, 10);
                break;
            case 'w':
                settle = (unsigned)strtoul(optarg, NULL, 10);
                break;
            case 's':
                size = (size_t)strtoul(optarg, NULL, 10);
                break;
            case 'k':
                keyexpr = optarg;
                break;
            case 'd':
                listen_s = (unsigned)strtoul(optarg, NULL, 10);
                break;
            case 'a':
                if (bench_start_is_input(optarg)) {
                    start_on_input = 1;
                } else {
                    start_ns = bench_parse_instant(optarg);
                    if (start_ns == 0) return usage();
                }
                break;
            case 'g':
                margin_ms = (unsigned)strtoul(optarg, NULL, 10);
                break;
            case 'r':
                ready_s = (unsigned)strtoul(optarg, NULL, 10);
                break;
            case 'b':
                window = strtoul(optarg, NULL, 10);
                break;
            case 'u':
                relay = strtoul(optarg, NULL, 10);
                break;
            case 'T':
                transport_name = optarg;
                break;
            case 'P':
                profile = optarg;
                break;
            default:
                return usage();
        }
    }
    if (op == NULL || size == 0) return usage();
    int (*run)(void) = NULL;
    for (size_t i = 0; i < sizeof OPS / sizeof OPS[0]; i++) {
        if (strcmp(op, OPS[i].name) == 0) run = OPS[i].run;
    }
    const int serves = strcmp(op, "queryable") == 0;
    const int receives = strcmp(op, "declare-recv") == 0;
    const int pairs = strcmp(op, "pair-put") == 0 || strcmp(op, "pair-steps") == 0;
    if (run == NULL && !serves && !receives && !pairs) return usage();
    if (profile != NULL && !pairs) {
        printf("op_probe: -P names the profile of the two sessions of pair-put and pair-steps\n");
        return 1;
    }
    const int steps = run == op_step || run == op_put_step;
    const int puts = run == op_put || run == op_put_step;
    if (steps && !HAS_STEP) {
        printf("op_probe: %s steps the session, and this build has no call that does (BENCH_ZEXT)\n", op);
        return 1;
    }
#ifndef BENCH_PROGRAM_TRANSPORT
    if (transport_name != NULL) {
        printf("op_probe: -T needs a build with BENCH_PROGRAM_TRANSPORT (wz only)\n");
        return 1;
    }
#endif
    if (transport_name != NULL && run == op_open) {
        printf("op_probe: %s opens a session an operation, and the program's transport carries one\n", op);
        return 1;
    }
    // The wait of every step the operations make (THE STEP).
    char stepped_end[256];
    if (steps && connect_to != NULL) {
        if (snprintf(stepped_end, sizeof stepped_end, "%s%s", connect_to, STEP_WAIT_TOUT) >= (int)sizeof stepped_end) {
            printf("op_probe: %s is too long an endpoint\n", connect_to);
            return 1;
        }
        connect_to = stepped_end;
    }
    if (PROGRAM_STEPS && run != op_none && !puts && !steps && !pairs) {
        printf("op_probe: %s waits for what a task of the library reads, and this library is of one thread\n", op);
        return 1;
    }
    if (receives && start_ns == 0 && !start_on_input) return usage();
    const int on_group = bench_endpoint_is_group(connect_to) || bench_endpoint_is_group(listen_on);
    if (relay > 65535 || (relay != 0) != (receives && !on_group)) return usage();
    const int batched = strcmp(op, "put-batched") == 0;
    if (batched != (window != 0)) return usage();
#if Z_FEATURE_BATCHING != 1
    if (batched) {
        printf("op_probe: this library is built without Z_FEATURE_BATCHING, so put-batched has no window\n");
        return 1;
    }
#endif
    if (z_view_keyexpr_from_str(&key, keyexpr) < 0) {
        printf("op_probe: %s is not a key expression\n", keyexpr);
        return 1;
    }
    struct sigaction term;
    memset(&term, 0, sizeof term);
    term.sa_handler = on_term;
    sigemptyset(&term.sa_mask);
    pthread_condattr_t monotonic;
    if (sigaction(SIGTERM, &term, NULL) != 0 || pthread_condattr_init(&monotonic) != 0 ||
        pthread_condattr_setclock(&monotonic, CLOCK_MONOTONIC) != 0 ||
        pthread_cond_init(&match_seen, &monotonic) != 0) {
        printf("op_probe: unable to set up its signal handler or its condition variable: %s\n", strerror(errno));
        return 1;
    }
    pthread_condattr_destroy(&monotonic);
    program = pthread_self();
    tells_rest = !on_group && strcmp(mode, "peer") == 0;
    rests = eventfd(0, EFD_CLOEXEC);
    if (rests < 0) {
        printf("op_probe: no event to be told the read task's rest by: %s\n", strerror(errno));
        return 1;
    }

    if (pairs) {
#if defined(BENCH_PROGRAM_TRANSPORT) && NP_BUILT
        return np_run(op, count, size, keyexpr, profile, start_on_input, begin_ns);
#else
        printf("op_probe: %s needs a build with BENCH_PROGRAM_TRANSPORT over a library with a time base and a step\n", op);
        return 1;
#endif
    }
    const int opens = run == op_open;
    uint64_t opened_ns = 0;
    if (!opens) {
        z_owned_config_t config;
        if (make_config(&config) < 0) {
            printf("op_probe: the configuration refused mode %s or its endpoint\n", mode);
            return 1;
        }
        const z_result_t rc = z_open(&session, z_move(config), NULL);
        if (rc < 0) {
            printf("op_probe: unable to open the session (%d) after %llu ms\n", (int)rc,
                   (unsigned long long)ms_since(begin_ns));
            return 1;
        }
        opened_ns = bench_now_ns();
    }
    if (serves) return serve(listen_s, start_ns, start_on_input, seconds, margin_ms, on_group, begin_ns);
    if (receives) {
        phase = PHASE_DECLARING;
        return receive(count, start_ns, start_on_input, seconds, margin_ms, ready_s, on_group, (uint16_t)relay,
                       begin_ns);
    }
    // Without an instant the peer's declarations get -w SECONDS; with one, the time until START.
    if (!opens && start_ns == 0 && !start_on_input) {
        work_until_ns(bench_now_ns() + (uint64_t)settle * 1000000000ULL);
    }
    phase = PHASE_DECLARING;
    if (puts) {
        z_publisher_options_t options;
        z_publisher_options_default(&options);
        const z_result_t rc = z_declare_publisher(z_loan(session), &publisher, z_loan(key), &options);
        if (rc < 0) {
            printf("op_probe: unable to declare the publisher (%d)\n", (int)rc);
            return 1;
        }
    }
    if (run == op_adv_put && declare_adv_publisher() != 0) return 1;
    if (puts || run == op_adv_put) {
        uint8_t *value = (uint8_t *)z_malloc(size);
        if (value == NULL) {
            printf("op_probe: no memory for a payload of %zu bytes\n", size);
            return 1;
        }
        memset(value, 1, size);
        z_bytes_from_buf(&payload, value, size, free_with_context, NULL);
    }
    if (run == op_get && on_group) {
        phase = PHASE_AWAITING_QUERYABLE;
        if (await_member(ready_s) < 0) return 1;
    } else if (run == op_get) {
        phase = PHASE_AWAITING_QUERYABLE;
        if (await_queryable(ready_s) < 0) return 1;
        z_drop(z_move(querier));
    } else if (start_on_input && !opens) {
        phase = PHASE_AWAITING_SUBSCRIBER;
        if (await_subscriber(puts, ready_s) < 0) return 1;
    }
    if (steps) {
        const int rc = take_the_steps();
        if (rc < 0) {
            printf("op_probe: the session's read task was not stopped (%d)\n", rc);
            return 1;
        }
    }
    if (start_on_input) {
        if (!opens) {
            printf("op_probe: the session open %llu ms after the start of the program\n",
                   (unsigned long long)((opened_ns - begin_ns) / 1000000ULL));
        }
        phase = PHASE_AWAITING_START;
        start_ns = bench_await_start("op_probe", begin_ns);
        if (start_ns == 0) return 1;
    }

    uint64_t t0;
    if (start_ns != 0) {
        const uint64_t ready = bench_now_ns();
        if (ready >= start_ns) {
            printf("op_probe: ready %llu ms after the start instant, %llu ms after the start of the program\n",
                   (unsigned long long)((ready - start_ns) / 1000000ULL), (unsigned long long)ms_since(begin_ns));
            return 1;
        }
        if (opens) {
            bench_sleep_until_ns(start_ns);
        } else {
            work_until_ns(start_ns);
        }
        t0 = start_ns;
    } else {
        t0 = bench_now_ns();
    }
    phase = PHASE_COUNTING;
    unsigned long done = 0, failed = 0, late = 0;
    int first_error = 0;
    const uint64_t span = (uint64_t)seconds * 1000000000ULL;
    const uint64_t slot = count > 0 ? span / count : span;
    // A window's later puts start after its earlier ones and not at a slot of their own, so one is late only
    // past the window's slots.
    const uint64_t late_after = batched ? slot * window : slot;
    // The opens' window: with no session but theirs, what the program did before the first is not theirs.
    if (opens) bench_window_open();
    uint64_t step_ns = t0 + STEP_NS;
    for (unsigned long i = 0; i < count; i++) {
        const uint64_t target = t0 + span * (batched ? i - i % window : i) / count;
        if (PROGRAM_STEPS && !steps && target >= step_ns) {
            step_session();
            step_ns += STEP_NS;
        }
        late += bench_now_ns() >= target + late_after;
        // Asked for whatever the time is, a past instant's sleep returning at once: skipped by an operation
        // that starts late, it would make the instructions counted a matter of how loaded the machine was.
        if (!batched || i % window == 0) bench_sleep_until_ns(target);
        atomic_store_explicit(&begun, i + 1, memory_order_relaxed);
        const int rc = batched ? put_in_window(i, count, window) : run();
        if (rc == 0) {
            done++;
        } else {
            if (failed == 0) first_error = rc;
            failed++;
        }
    }
    if (opens) bench_window_close();
    const uint64_t ended = bench_now_ns();
    const uint64_t overrun_us = ended >= t0 + span + slot ? (ended - t0 - span) / 1000ULL : 0;
    bench_sleep_until_ns(t0 + span);
    phase = PHASE_HOLDING;
    printf("op_probe op=%s done=%lu failed=%lu late=%lu replies=%lu overrun_us=%llu", op, done, failed, late,
           atomic_load_explicit(&replies, memory_order_relaxed), (unsigned long long)overrun_us);
    if (failed != 0) printf(" first_error=%d", first_error);
    if (opens) {
        printf(" heard=%lu", atomic_load_explicit(&heard, memory_order_relaxed));
    } else {
        printf(" peers_at_end=%d", bench_members(z_loan(session)));
    }
    if (start_ns != 0 && !opens) {
        printf(" open_lead_ms=%llu", (unsigned long long)((start_ns - opened_ns) / 1000000ULL));
    }
    printf("\n");
    fflush(stdout);
    const uint64_t leave_ns = t0 + span + (uint64_t)margin_ms * 1000000ULL;
    if (opens) {
        bench_sleep_until_ns(leave_ns);
    } else {
        work_until_ns(leave_ns);
    }

    if (puts) z_drop(z_move(publisher));
#ifdef HAS_ADVANCED
    if (run == op_adv_put) z_drop(z_move(adv_publisher));
#endif
    if (puts || run == op_adv_put) z_drop(z_move(payload));
    if (!opens) z_drop(z_move(session));
#ifdef BENCH_PROGRAM_TRANSPORT
    if (transport_name != NULL) pt_let_go();
#endif
    return 0;
}

#else
int main(void) {
    printf("op_probe: this library is built without one of publication, subscription, query, queryable and "
           "matching\n");
    return 1;
}
#endif
