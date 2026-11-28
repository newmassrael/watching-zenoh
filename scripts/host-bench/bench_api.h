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
//     does not (it has the publication, the subscription and no batching);
//   * the wait for a publisher's first subscriber (bench_wait_matching): a put before the subscriber's
//     declaration reached the publisher reaches nobody and is counted as lost, so a bench waits for the
//     fact, the publisher's matching status, and not for a time. It answers BENCH_MATCHED once a subscriber
//     matches, BENCH_UNMATCHED when none did in its bound, BENCH_LISTENER_REFUSED when the library refused
//     the listener, and BENCH_NO_MATCHING_STATUS for a zenoh-pico built without Z_FEATURE_MATCHING, which
//     keeps no status to wait for (built without Z_FEATURE_INTEREST, as the default build ties the two, it
//     keeps no write filter either, and a put goes out whether a subscriber is known or not).
//
// BENCH_ZENOHC is defined by the build for a zenoh-c family (the zenoh-c library or the wz library
// that stands in for it); without it the source is built for zenoh-pico or the wz pico ABI.
#ifndef WZ_HOST_BENCH_API_H
#define WZ_HOST_BENCH_API_H

#include <stdio.h>
#include <string.h>

#define BENCH_MATCHED 1
#define BENCH_UNMATCHED 0
#define BENCH_LISTENER_REFUSED (-1)
#define BENCH_NO_MATCHING_STATUS 2

#ifdef BENCH_ZENOHC

#include "zenoh.h"

#define Z_FEATURE_PUBLICATION 1
#define Z_FEATURE_SUBSCRIPTION 1
#define Z_FEATURE_BATCHING 0

static inline int bench_config_insert(z_loaned_config_t *config, const char *key, const char *value) {
    char json[512];
    const int is_list = strcmp(key, Z_CONFIG_LISTEN_KEY) == 0 || strcmp(key, Z_CONFIG_CONNECT_KEY) == 0;
    snprintf(json, sizeof json, is_list ? "[\"%s\"]" : "\"%s\"", value);
    return zc_config_insert_json5(config, key, json);
}
#define BENCH_CONFIG_INSERT(config, key, value) bench_config_insert(z_loan_mut(config), (key), (value))

// zenoh-c's stable API reads the status; the publisher asks it every 10 ms, a look that no count includes.
#include <unistd.h>
static inline int bench_wait_matching(const z_loaned_session_t *session, const z_loaned_publisher_t *publisher,
                                      unsigned bound_s) {
    (void)session;
    for (unsigned long i = 0; i < (unsigned long)bound_s * 100UL; i++) {
        z_matching_status_t status;
        if (z_publisher_get_matching_status(publisher, &status) == 0 && status.matching) return BENCH_MATCHED;
        usleep(10000);
    }
    return BENCH_UNMATCHED;
}

#else

#include "zenoh-pico.h"

#define BENCH_CONFIG_INSERT(config, key, value) zp_config_insert(z_loan_mut(config), (key), (value))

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

static inline int bench_wait_matching(const z_loaned_session_t *session, const z_loaned_publisher_t *publisher,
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
// reads the status between spins, up to the bound on CLOCK_MONOTONIC.
#include <time.h>
static inline int bench_wait_matching(const z_loaned_session_t *session, const z_loaned_publisher_t *publisher,
                                      unsigned bound_s) {
    struct timespec now;
    clock_gettime(CLOCK_MONOTONIC, &now);
    const time_t until = now.tv_sec + (time_t)bound_s;
    for (;;) {
        z_matching_status_t status;
        if (z_publisher_get_matching_status(publisher, &status) == 0 && status.matching) return BENCH_MATCHED;
        clock_gettime(CLOCK_MONOTONIC, &now);
        if (now.tv_sec >= until) return BENCH_UNMATCHED;
        (void)zp_spin_once(session);
    }
}

#else

static inline int bench_wait_matching(const z_loaned_session_t *session, const z_loaned_publisher_t *publisher,
                                      unsigned bound_s) {
    (void)session;
    (void)publisher;
    (void)bound_s;
    return BENCH_NO_MATCHING_STATUS;
}

#endif

#endif

#endif
