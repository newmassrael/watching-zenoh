// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
// What the host benches (paced_pub.c, count_sub.c, op_probe.c) need of a zenoh C API, in the one place where
// zenoh-pico's and zenoh-c's differ, so the same source is built against either:
//
//   * the header (zenoh-pico.h or zenoh.h);
//   * how a config value is stated: zenoh-pico takes the text of the value, zenoh-c takes JSON5 (the
//     mode is a string, an endpoint key a list);
//   * the Z_FEATURE_* macros the benches test, which zenoh-pico's configuration defines and zenoh-c's
//     does not (it has the publication, the subscription, tasks of its own that read its links, and no
//     batching);
//   * the wait for a publisher's first subscriber (bench_wait_matching): a put before the subscriber's
//     declaration reached the publisher reaches nobody and is counted as lost, so a bench waits for the
//     fact, the publisher's matching status, and not for a time. It answers BENCH_MATCHED once a subscriber
//     matches, BENCH_UNMATCHED when none did in its bound, BENCH_LISTENER_REFUSED when the library refused
//     the listener, and BENCH_NO_MATCHING_STATUS for a zenoh-pico built without Z_FEATURE_MATCHING, which
//     keeps no status to wait for (built without Z_FEATURE_INTEREST, as the default build ties the two, it
//     keeps no write filter either, and a put goes out whether a subscriber is known or not);
//   * on a multicast group, the fact the group gives instead (BENCH_MEMBER_HEARD). zenoh-pico without
//     Z_FEATURE_MULTICAST_DECLARATIONS, its default, and wz's pico ABI at the same default, send a group no
//     Interest (`vendor/zenoh-pico/src/net/primitives.c` @ `|| (zn->_tp._type == _Z_TRANSPORT_MULTICAST_TYPE)`)
//     and a member that joins is told no declaration made before it joined, so a publisher's write filter never
//     learns the subscriber of a receiver that was ready first, and its matching status stays unmatched; a put
//     goes to the group whatever the filter says
//     (`vendor/zenoh-pico/src/api/api.c` @ `session->_tp._type == _Z_TRANSPORT_MULTICAST_TYPE ||`). What
//     the group does tell is its members: a member is listed (z_info_peers_zid) once its JOIN was heard. A
//     receiver on the group says it is ready only once its subscriber is declared, and the publisher's own
//     JOIN went to the group when its session opened, so a member heard is the publisher's readiness there,
//     an event that comes within a member's join interval and not a bound that runs out;
//   * the members a session lists (bench_members, bench_wait_members), the one fact both ends of a run read about
//     each other: a receiver on a group says it heard the sender only once the sender is listed, as a member's
//     frames are taken only from a member whose JOIN was heard
//     (`vendor/zenoh-pico/src/transport/multicast/rx.c` @ `Dropping _Z_FRAME from unknown peer`), so the sender's
//     member heard says nothing of the receiver's; and a receiver ends once its sender is no longer listed, as a
//     session takes a peer's close after everything the peer sent before it.
//
// BENCH_ZENOHC is defined by the build for a zenoh-c family (the zenoh-c library or the wz library
// that stands in for it); without it the source is built for zenoh-pico or the wz pico ABI.
#ifndef WZ_HOST_BENCH_API_H
#define WZ_HOST_BENCH_API_H

#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

#include "bench_window.h"

#define BENCH_MATCHED 1
#define BENCH_UNMATCHED 0
#define BENCH_LISTENER_REFUSED (-1)
#define BENCH_NO_MATCHING_STATUS 2
#define BENCH_MEMBER_HEARD 3

// Whether an endpoint names a multicast group: udp/ and an IPv4 address of 224.0.0.0/4 or an IPv6 one of ff00::/8.
static inline int bench_endpoint_is_group(const char *endpoint) {
    if (endpoint == NULL || strncmp(endpoint, "udp/", 4) != 0) return 0;
    const char *address = endpoint + 4;
    if (address[0] == '[') return (address[1] == 'f' || address[1] == 'F') && (address[2] == 'f' || address[2] == 'F');
    const int first = atoi(address);
    return first >= 224 && first <= 239;
}

#ifdef BENCH_ZENOHC

#include "zenoh.h"

#define Z_FEATURE_PUBLICATION 1
#define Z_FEATURE_SUBSCRIPTION 1
#define Z_FEATURE_BATCHING 0
// zenoh-c reads its links on tasks of its own, so a bench of it waits and never spins a session (zenoh-c has
// no zp_spin_once).
#define Z_FEATURE_MULTI_THREAD 1

static inline int bench_config_insert(z_loaned_config_t *config, const char *key, const char *value) {
    char json[512];
    const int is_list = strcmp(key, Z_CONFIG_LISTEN_KEY) == 0 || strcmp(key, Z_CONFIG_CONNECT_KEY) == 0;
    snprintf(json, sizeof json, is_list ? "[\"%s\"]" : "\"%s\"", value);
    return zc_config_insert_json5(config, key, json);
}
#define BENCH_CONFIG_INSERT(config, key, value) bench_config_insert(z_loan_mut(config), (key), (value))

#include <unistd.h>

// A look between two reads of the session's members: zenoh-c reads its links on tasks of its own.
static inline void bench_member_look(const z_loaned_session_t *session) {
    (void)session;
    usleep(10000);
}

#else

#include "zenoh-pico.h"

#define BENCH_CONFIG_INSERT(config, key, value) zp_config_insert(z_loan_mut(config), (key), (value))

#if Z_FEATURE_MULTICAST_DECLARATIONS == 1
// The group is told and asked what a unicast face is, write filters included, so its members match as peers do.
#define BENCH_GROUP_MATCHES 1
#else
#define BENCH_GROUP_MATCHES 0
#endif

// A look between two reads of the session's members: every 10 ms on a library that reads its link on a task of its
// own, a spin of the session on a library of one thread, which reads its link only then.
static inline void bench_member_look(const z_loaned_session_t *session) {
#if Z_FEATURE_MULTI_THREAD == 1
    (void)session;
    const struct timespec look = {0, 10000000L};
    nanosleep(&look, NULL);
#else
    (void)zp_spin_once(session);
#endif
}

#endif

__attribute__((unused)) static void bench_count_member(const z_id_t *id, void *context) {
    (void)id;
    (*(int *)context)++;
}

// The members the session lists now (the peers it holds a transport with, on a group the members whose JOIN it
// heard), or -1 when the library refused the list.
static inline int bench_members(const z_loaned_session_t *session) {
    int members = 0;
    z_owned_closure_zid_t callback;
    z_closure(&callback, bench_count_member, NULL, &members);
    if (z_info_peers_zid(session, z_move(callback)) < 0) return -1;
    return members;
}

// Waits until the session lists a member (listed 1) or lists none (listed 0), up to bound_s on CLOCK_MONOTONIC, the
// list read between looks (bench_member_look), which no count includes as the library tells no listener of a member:
// 1 once it does, 0 when the bound ran out or the library refused the list.
static inline int bench_wait_members(const z_loaned_session_t *session, unsigned bound_s, int listed) {
    struct timespec now;
    clock_gettime(CLOCK_MONOTONIC, &now);
    const time_t until = now.tv_sec + (time_t)bound_s;
    for (;;) {
        const int members = bench_members(session);
        if (listed ? members > 0 : members == 0) return 1;
        clock_gettime(CLOCK_MONOTONIC, &now);
        if (now.tv_sec >= until) return 0;
        bench_member_look(session);
    }
}

// Waits until standard input has a line or has ended, the session at work meanwhile: a library of one thread accepts
// and answers its peer only in the program's spins, so one that listens and waited in the read alone would refuse
// every dial made before the line came. One that reads its links on tasks of its own waits in the read that follows.
static inline void bench_work_until_line(const z_loaned_session_t *session) {
#if Z_FEATURE_MULTI_THREAD == 1
    (void)session;
#else
    while (!bench_end_line_due()) (void)zp_spin_once(session);
#endif
}

// On a group, waits for a member heard, the process at the other end of the run, and says so:
//
//   <program>: heard a member of the group <ms> ms after the start of the program
//
// or, should standard input give a line first (the other process ended unheard), stops waiting and leaves that line
// for the one who reads the end. The script bounds the wait: it stops a run whose other end it did not start.
__attribute__((unused)) static void bench_await_member(const char *program, const z_loaned_session_t *session,
                                                       uint64_t begin_ns) {
    for (;;) {
        if (bench_members(session) > 0) {
            printf("%s: heard a member of the group %llu ms after the start of the program\n", program,
                   (unsigned long long)((bench_now_ns() - begin_ns) / 1000000ULL));
            fflush(stdout);
            return;
        }
        if (bench_end_line_due()) return;
        bench_member_look(session);
    }
}

#ifdef BENCH_ZENOHC

// zenoh-c's stable API reads the status; the publisher asks it every 10 ms, a look that no count includes. zenoh
// announces a session's subscribers on every group it holds, so a group's member is matched as a peer is.
static inline int bench_wait_matching(const z_loaned_session_t *session, const z_loaned_publisher_t *publisher,
                                      unsigned bound_s, int on_group) {
    (void)session;
    (void)on_group;
    for (unsigned long i = 0; i < (unsigned long)bound_s * 100UL; i++) {
        z_matching_status_t status;
        if (z_publisher_get_matching_status(publisher, &status) == 0 && status.matching) return BENCH_MATCHED;
        usleep(10000);
    }
    return BENCH_UNMATCHED;
}

#else

#if Z_FEATURE_MATCHING == 1 && Z_FEATURE_MULTI_THREAD == 1

#include <errno.h>
#include <pthread.h>
#include <time.h>

// zenoh-pico's publisher, and wz's, tells a change of its status to a matching listener from the task that
// reads the link, so the wait is for that call: the listener is declared, the status read once (a subscriber
// already matched changes nothing and calls no listener), and the listener undeclared before the bench
// counts anything, so the counted puts run with none.
__attribute__((unused)) static pthread_mutex_t bench_match_lock = PTHREAD_MUTEX_INITIALIZER;
__attribute__((unused)) static pthread_cond_t bench_match_seen = PTHREAD_COND_INITIALIZER;
__attribute__((unused)) static int bench_matched;

__attribute__((unused)) static void bench_on_matching(const z_matching_status_t *status, void *context) {
    (void)context;
    if (!status->matching) return;
    pthread_mutex_lock(&bench_match_lock);
    bench_matched = 1;
    pthread_cond_signal(&bench_match_seen);
    pthread_mutex_unlock(&bench_match_lock);
}

static inline int bench_wait_status(const z_loaned_session_t *session, const z_loaned_publisher_t *publisher,
                                    unsigned bound_s) {
    (void)session;
    pthread_mutex_lock(&bench_match_lock);
    bench_matched = 0;
    pthread_mutex_unlock(&bench_match_lock);
    z_owned_closure_matching_status_t callback;
    z_closure_matching_status(&callback, bench_on_matching, NULL, NULL);
    z_owned_matching_listener_t listener;
    if (z_publisher_declare_matching_listener(publisher, &listener, z_closure_matching_status_move(&callback)) < 0) {
        return BENCH_LISTENER_REFUSED;
    }
    z_matching_status_t status;
    const int now_matching = z_publisher_get_matching_status(publisher, &status) == 0 && status.matching;
    // pthread_cond_timedwait's deadline is on the condition's clock, CLOCK_REALTIME for a static one.
    struct timespec deadline;
    clock_gettime(CLOCK_REALTIME, &deadline);
    deadline.tv_sec += (time_t)bound_s;
    pthread_mutex_lock(&bench_match_lock);
    if (now_matching) bench_matched = 1;
    int waited = 0;
    while (!bench_matched && waited != ETIMEDOUT) {
        waited = pthread_cond_timedwait(&bench_match_seen, &bench_match_lock, &deadline);
    }
    const int matched = bench_matched;
    pthread_mutex_unlock(&bench_match_lock);
    z_undeclare_matching_listener(z_matching_listener_move(&listener));
    return matched ? BENCH_MATCHED : BENCH_UNMATCHED;
}

#elif Z_FEATURE_MATCHING == 1

// A library of one thread reads its link only when the program spins it, so the wait spins the session and
// reads the status between spins, up to the bound on CLOCK_MONOTONIC. A spin that found nothing to do is
// followed by a rest, so what the wait executes is a few looks and not as many as the host had time for.
static inline int bench_wait_status(const z_loaned_session_t *session, const z_loaned_publisher_t *publisher,
                                    unsigned bound_s) {
    struct timespec now;
    clock_gettime(CLOCK_MONOTONIC, &now);
    const time_t until = now.tv_sec + (time_t)bound_s;
    for (;;) {
        z_matching_status_t status;
        if (z_publisher_get_matching_status(publisher, &status) == 0 && status.matching) return BENCH_MATCHED;
        clock_gettime(CLOCK_MONOTONIC, &now);
        if (now.tv_sec >= until) return BENCH_UNMATCHED;
        if (!zp_spin_once(session)) {
            const struct timespec rest = {0, 10000000L};
            nanosleep(&rest, NULL);
        }
    }
}

#else

static inline int bench_wait_status(const z_loaned_session_t *session, const z_loaned_publisher_t *publisher,
                                    unsigned bound_s) {
    (void)session;
    (void)publisher;
    (void)bound_s;
    return BENCH_NO_MATCHING_STATUS;
}

#endif

// The publisher's readiness: its matching status, or on a group whose write filter learns no member the member's
// JOIN heard (the header above). on_group says whether the session's endpoint is a group (bench_endpoint_is_group).
static inline int bench_wait_matching(const z_loaned_session_t *session, const z_loaned_publisher_t *publisher,
                                      unsigned bound_s, int on_group) {
#if BENCH_GROUP_MATCHES == 0
    if (on_group) return bench_wait_members(session, bound_s, 1) ? BENCH_MEMBER_HEARD : BENCH_UNMATCHED;
#else
    (void)on_group;
#endif
    return bench_wait_status(session, publisher, bound_s);
}

#endif

#endif
