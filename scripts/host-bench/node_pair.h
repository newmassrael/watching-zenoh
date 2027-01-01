// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
// Two nodes of one process on its one thread, over a transport and a time the program supplies (zext/transport.h,
// zext/node.h): op_probe.c's pair-put and pair-steps.
//
// The first session listens and holds a publisher whose put waits for room (BLOCK), every other option the default; the
// second dials it and subscribes. Their link is a stream the program keeps in memory: a send leaves its bytes for the
// other end, and the program hands them in between two operations. The time both run on stands until the program moves
// it, NP_TICK_MS an operation, and says so. Neither scouts, a step waits for no input, and where the build has shared
// key ids both hold one list with the key in it. Both open under the session profile the program is given, where it is
// given one, and under the build's defaults where it is not.
//
// One operation is a put of a static buffer and two turns of the first session: of a library of one thread zp_spin_once,
// of one with threads zext_session_step of a session the application drives. The put is made in np_puts and the two
// turns in np_steps, each out of line, so that a counter told to collect inside one of them alone
// (valgrind --toggle-collect) counts the first session and nothing of the second, of the stream or of the time.
#ifndef NODE_PAIR_H
#define NODE_PAIR_H

#include <stdint.h>
#include <stdio.h>
#include <string.h>

#include "bench_api.h"
#include "bench_window.h"
#include "zext.h"

#if Z_FEATURE_MULTI_THREAD == 1 && (!defined(ZEXT_FEATURE_CONFIG_DRIVE) || ZEXT_FEATURE_CONFIG_DRIVE != 1 || \
                                    !defined(ZEXT_FEATURE_SESSION_STEP) || ZEXT_FEATURE_SESSION_STEP != 1)
#define NP_BUILT 0
#elif !defined(ZEXT_FEATURE_TIME_BASE) || ZEXT_FEATURE_TIME_BASE != 1
#define NP_BUILT 0
#else
#define NP_BUILT 1
#endif

#if NP_BUILT

#define NP_LOCATOR "tcp/192.0.2.1:7447"
#define NP_DIALLER "tcp/192.0.2.2:40001"
#define NP_TICK_MS 1
// The bytes an end may have waiting for it, and how many are handed in by one call.
#define NP_ROOM 65536
#define NP_PART 1024
// The most passes an open's answer, or the peer's subscriber, is turned for.
#define NP_TURNS 1000

struct np_end {
    zext_transport_storage_t storage;
    zext_owned_transport_t transport;
    z_owned_session_t session;
    zext_link_t link;
    int linked;
    size_t held;
    uint8_t unread[NP_ROOM];
};

static struct {
    struct np_end ends[2];
    zext_link_t listener;
    int dialled;
    // The second session's open is under way, whose sends the first answers before they return.
    int opening;
    int refused;
    uint64_t now_ns;
    zext_time_base_storage_t time_storage;
    zext_owned_time_base_t time;
    z_owned_publisher_t publisher;
    unsigned long samples;
    uint8_t value[NP_PART];
    size_t size;
} np;

static uint64_t np_now(void *context) {
    (void)context;
    return np.now_ns;
}

static void np_time_goes(void) {
    np.now_ns += NP_TICK_MS * 1000000ULL;
    if (zext_time_base_advanced(zext_time_base_loan(&np.time)) != Z_OK) np.refused = 1;
}

static int np_step(struct np_end *end) {
#if Z_FEATURE_MULTI_THREAD == 1
    zext_session_step_report_t report = {.struct_size = sizeof report};
    return zext_session_step(z_loan(end->session), 0, &report);
#else
    return zp_spin_once(z_loan(end->session)) ? 0 : -1;
#endif
}

// What waits for `end` handed in, as far as its session takes it now.
static void np_hand_in(struct np_end *end) {
    size_t taken = 0;
    while (end->linked && taken < end->held) {
        const size_t left = end->held - taken;
        const size_t part = left < NP_PART ? left : NP_PART;
        const z_result_t rc =
            zext_transport_received(zext_transport_loan(&end->transport), end->link, end->unread + taken, part, NULL);
        if (rc == ZEXT_ERR_LINK_FULL) break;
        if (rc != Z_OK) {
            np.refused = 1;
            return;
        }
        taken += part;
    }
    end->held -= taken;
    memmove(end->unread, end->unread + taken, end->held);
}

// What lies between the two carried: the dialled stream accepted, and what each end sent handed to the other.
static void np_carry(void) {
    struct np_end *first = &np.ends[0];
    if (np.dialled && !first->linked) {
        if (zext_transport_accepted(zext_transport_loan(&first->transport), np.listener, NP_DIALLER, &first->link) !=
            Z_OK) {
            np.refused = 1;
            return;
        }
        first->linked = 1;
    }
    np_hand_in(first);
    np_hand_in(&np.ends[1]);
}

static zext_link_result_t np_open(void *context, zext_link_t link, zext_link_kind_t kind, const char *locator) {
    struct np_end *end = context;
    (void)locator;
    if (kind == ZEXT_LINK_STREAM_LISTEN) {
        np.listener = link;
        return ZEXT_LINK_OK;
    }
    if (kind != ZEXT_LINK_STREAM_DIAL || np.dialled) return ZEXT_LINK_FAILED;
    end->link = link;
    end->linked = 1;
    np.dialled = 1;
    return ZEXT_LINK_OK;
}

static zext_link_result_t np_send(void *context, zext_link_t link, const uint8_t *data, size_t len, size_t *written) {
    struct np_end *other = context == (void *)&np.ends[0] ? &np.ends[1] : &np.ends[0];
    (void)link;
    if (len > NP_ROOM - other->held) return ZEXT_LINK_WOULD_BLOCK;
    memcpy(other->unread + other->held, data, len);
    other->held += len;
    *written = len;
    // The dialling session's open waits for an answer that no other thread brings.
    if (np.opening && other == &np.ends[0]) {
        for (int turn = 0; turn < NP_TURNS && np.ends[1].held == 0; turn++) {
            np_carry();
            if (np_step(&np.ends[0]) != 0) np.refused = 1;
            if (np.refused) break;
        }
        np_hand_in(&np.ends[1]);
    }
    return ZEXT_LINK_OK;
}

static void np_close(void *context, zext_link_t link) {
    struct np_end *end = context;
    if (end->linked && end->link == link) end->linked = 0;
}

static void np_drained(void *context, zext_link_t link) {
    (void)context;
    (void)link;
}

static void np_on_sample(z_loaned_sample_t *sample, void *context) {
    (void)sample;
    (void)context;
    np.samples++;
}

// The session of ends[at] opened, the first listening and the second dialling: 0, or the code of what refused it.
static int np_open_session(int at, const char *keyexpr, const char *profile) {
    struct np_end *end = &np.ends[at];
    zext_transport_t calls;
    memset(&calls, 0, sizeof calls);
    calls.struct_size = sizeof calls;
    calls.context = end;
    calls.open = np_open;
    calls.send = np_send;
    calls.close = np_close;
    calls.drained = np_drained;
    int rc = zext_transport_new(&end->transport, &end->storage, &calls);
    if (rc != Z_OK) return rc;
    z_owned_config_t config;
    z_config_default(&config);
    z_loaned_config_t *to = z_config_loan_mut(&config);
    rc = BENCH_CONFIG_INSERT(config, Z_CONFIG_MODE_KEY, "peer");
    if (rc == Z_OK) rc = BENCH_CONFIG_INSERT(config, Z_CONFIG_MULTICAST_SCOUTING_KEY, "false");
    if (rc == Z_OK) rc = BENCH_CONFIG_INSERT(config, at == 0 ? Z_CONFIG_LISTEN_KEY : Z_CONFIG_CONNECT_KEY, NP_LOCATOR);
#if defined(ZEXT_FEATURE_CONFIG_POLICY) && ZEXT_FEATURE_CONFIG_POLICY == 1
    if (rc == Z_OK && profile != NULL) rc = zext_config_set_profile(to, profile);
#else
    if (profile != NULL) rc = ZEXT_ERR_UNSUPPORTED;
#endif
    if (rc == Z_OK) rc = zext_config_set_transport(to, zext_transport_loan(&end->transport));
    if (rc == Z_OK) rc = zext_config_set_time_base(to, zext_time_base_loan(&np.time));
#if Z_FEATURE_MULTI_THREAD == 1
    if (rc == Z_OK) rc = zext_config_set_drive(to, ZEXT_DRIVE_APPLICATION);
#elif defined(ZEXT_FEATURE_CONFIG_DOCUMENT) && ZEXT_FEATURE_CONFIG_DOCUMENT == 1
    if (rc == Z_OK) rc = zext_config_apply_document(to, "{ zext: { limits: { PICO_SOCKET_TIMEOUT_MS: 0 } } }");
#endif
#if defined(ZEXT_FEATURE_SHARED_KEY_IDS) && ZEXT_FEATURE_SHARED_KEY_IDS == 1
    const uint16_t ids[] = {1};
    const char *const keys[] = {keyexpr};
    if (rc == Z_OK) rc = zext_config_set_key_ids(to, ids, keys, 1);
#else
    (void)keyexpr;
#endif
    if (rc != Z_OK) {
        z_drop(z_move(config));
        return rc;
    }
    np.opening = at;
    rc = z_open(&end->session, z_move(config), NULL);
    np.opening = 0;
    return rc;
}

// Everything that lies between the two carried, and the second session turned.
static void np_settle(void) {
    np_carry();
    if (np_step(&np.ends[1]) != 0) np.refused = 1;
    np_carry();
}

__attribute__((noinline)) static int np_puts(void) {
    z_owned_bytes_t payload;
    z_bytes_from_static_buf(&payload, np.value, np.size);
    const int rc = z_publisher_put(z_loan(np.publisher), z_move(payload), NULL);
    // No tail call, which would leave the put to the caller.
    __asm__ volatile("");
    return rc;
}

__attribute__((noinline)) static int np_steps(void) {
    const int first = np_step(&np.ends[0]);
    const int second = np_step(&np.ends[0]);
    return first != 0 ? first : second;
}

// The operation `op` done `count` times with a payload of `size` bytes, once the start was given where it is read
// from standard input: the program's exit status, its last line printed (op_probe.c).
static int np_run(const char *op, unsigned long count, size_t size, const char *keyexpr, const char *profile,
                  int start_on_input, uint64_t begin_ns) {
    if (size > sizeof np.value) {
        printf("op_probe: %s puts at most %zu bytes\n", op, sizeof np.value);
        return 1;
    }
    np.size = size;
    memset(np.value, 1, size);
    np.now_ns = 1000000000ULL;
    const zext_time_base_t time = {.struct_size = sizeof time, .context = NULL, .now_ns = np_now, .drop = NULL};
    int rc = zext_time_base_new(&np.time, &np.time_storage, &time);
    if (rc == Z_OK) rc = np_open_session(0, keyexpr, profile);
    if (rc == Z_OK) rc = np_open_session(1, keyexpr, profile);
    if (rc != Z_OK || np.refused) {
        printf("op_probe: %s did not open its two sessions (%d)\n", op, rc);
        return 1;
    }
    z_view_keyexpr_t key;
    z_owned_closure_sample_t callback;
    z_owned_subscriber_t subscriber;
    z_publisher_options_t options;
    z_publisher_options_default(&options);
    options.congestion_control = Z_CONGESTION_CONTROL_BLOCK;
    rc = z_view_keyexpr_from_str(&key, keyexpr);
    if (rc == Z_OK) rc = z_declare_publisher(z_loan(np.ends[0].session), &np.publisher, z_loan(key), &options);
    z_closure(&callback, np_on_sample, NULL, NULL);
    if (rc == Z_OK) {
        rc = z_declare_subscriber(z_loan(np.ends[1].session), &subscriber, z_loan(key), z_move(callback), NULL);
    }
    if (rc != Z_OK) {
        printf("op_probe: %s did not declare its publisher and its subscriber (%d)\n", op, rc);
        return 1;
    }
    z_matching_status_t status = {.matching = false};
    for (int turn = 0; turn < NP_TURNS && !status.matching && !np.refused; turn++) {
        np_time_goes();
        np_settle();
        if (np_steps() != 0 || z_publisher_get_matching_status(z_loan(np.publisher), &status) != Z_OK) np.refused = 1;
    }
    if (!status.matching || np.refused) {
        printf("op_probe: %s: the publisher never met the subscriber\n", op);
        return 1;
    }
    if (start_on_input && bench_await_start("op_probe", begin_ns) == 0) return 1;
    unsigned long done = 0;
    int first_error = 0;
    for (unsigned long i = 0; i < count; i++) {
        np_time_goes();
        const int put = np_puts();
        const int steps = np_steps();
        np_settle();
        rc = put != 0 ? put : steps;
        if (rc == 0) {
            done++;
        } else if (first_error == 0) {
            first_error = rc;
        }
    }
    printf("op_probe op=%s done=%lu failed=%lu late=0 replies=0 overrun_us=0 samples=%lu profile=%s", op, done, count - done,
           np.samples, profile != NULL ? "stated" : "none");
    if (first_error != 0) printf(" first_error=%d", first_error);
    printf("\n");
    // A count whose puts did not all arrive is of another path than a put that is sent.
    const int whole = np.samples == count && !np.refused;
    if (!whole) printf("op_probe: %s: %lu of %lu puts arrived\n", op, np.samples, count);
    fflush(stdout);
    z_drop(z_move(np.publisher));
    z_drop(z_move(subscriber));
    np_settle();
    z_drop(z_move(np.ends[1].session));
    np_hand_in(&np.ends[0]);
    z_drop(z_move(np.ends[0].session));
    zext_transport_drop(zext_transport_move(&np.ends[1].transport));
    zext_transport_drop(zext_transport_move(&np.ends[0].transport));
    zext_time_base_drop(zext_time_base_move(&np.time));
    return whole ? 0 : 1;
}

#endif  // NP_BUILT

#endif
