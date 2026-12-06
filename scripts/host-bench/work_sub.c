// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
// A subscriber that does WORK in its callback and reports what it counted with the time it read the
// count, for the fan-in step of scripts/host-bench/parity.py: several of upstream's z_pub_thr publish
// to this one subscriber, and the rate it is delivered at is read from two of its reports. The upstream
// throughput subscriber does no work in its callback and prints a rate only for an interval it
// received something in, so neither the cost of a callback that takes time nor a stall shows in it.
//
// It uses only the C API the upstream examples use (bench_api.h), so the SAME source is built against
// each library of a family (scripts/pico-compare.sh parity).
//
//   work_sub -m peer -l ENDPOINT [-k KEY] [-w MICROSECONDS] [-i MILLISECONDS] [-n]
//
// -w is the time each call of the callback spins on CLOCK_MONOTONIC before it counts the sample (0, the
// default, does no work); it spins and does not sleep because a sleep gives the thread back to the
// library, which is not the cost of a callback that computes. -i is the interval of the reports (100).
// -n turns multicast scouting off, so the subscriber meets only the publishers of its run and never a
// node of another run on the host; zenoh-pico's peer does not scout here, and takes it as given.
//
// It says it is ready once its subscriber is declared (bench_window.h, the start on readiness), its
// listener bound by then, and from then on prints one line an interval,
//
//   work_sub received=<n> at_ns=<instant on CLOCK_MONOTONIC>
//
// until it is stopped by a signal: n is every sample counted since the start, so a reader takes a rate
// from any two lines and a lost line costs no count.
//
// Against a library of one thread (Z_FEATURE_MULTI_THREAD 0) no task reads for the program, so it spins
// its session between reports itself, with no sleep between spins.
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

#include "bench_api.h"
#include "bench_window.h"

#if Z_FEATURE_SUBSCRIPTION == 1

static _Atomic unsigned long received;
// Written once before the subscriber is declared, read by every call of the callback after it.
static uint64_t work_ns;

static void on_sample(z_loaned_sample_t *sample, void *context) {
    (void)sample;
    (void)context;
    if (work_ns != 0) {
        const uint64_t until = bench_now_ns() + work_ns;
        while (bench_now_ns() < until) {
        }
    }
    atomic_fetch_add_explicit(&received, 1, memory_order_relaxed);
}

static void drop_context(void *context) { (void)context; }

static void report(void) {
    const unsigned long count = atomic_load_explicit(&received, memory_order_relaxed);
    printf("work_sub received=%lu at_ns=%llu\n", count, (unsigned long long)bench_now_ns());
    fflush(stdout);
}

int main(int argc, char **argv) {
    const uint64_t begin_ns = bench_now_ns();
    const char *keyexpr = "test/thr";
    unsigned long interval_ms = 100;

    z_owned_config_t config;
    z_config_default(&config);
    int opt;
    while ((opt = getopt(argc, argv, "k:l:m:w:i:n")) != -1) {
        switch (opt) {
            case 'k':
                keyexpr = optarg;
                break;
            case 'l':
                BENCH_CONFIG_INSERT(config, Z_CONFIG_LISTEN_KEY, optarg);
                break;
            case 'm':
                BENCH_CONFIG_INSERT(config, Z_CONFIG_MODE_KEY, optarg);
                break;
            case 'w':
                work_ns = (uint64_t)strtoull(optarg, NULL, 10) * 1000ULL;
                break;
            case 'i':
                interval_ms = strtoul(optarg, NULL, 10);
                break;
            case 'n':
#ifdef BENCH_ZENOHC
                if (zc_config_insert_json5(z_loan_mut(config), Z_CONFIG_MULTICAST_SCOUTING_KEY, "false") < 0) {
                    printf("work_sub: unable to turn multicast scouting off\n");
                    return 1;
                }
#endif
                break;
            default:
                fprintf(stderr, "usage: work_sub -m peer -l ENDPOINT [-k KEY] [-w MICROSECONDS] [-i MILLISECONDS] [-n]\n");
                return 2;
        }
    }
    if (interval_ms == 0) {
        fprintf(stderr, "work_sub: -i takes a positive number of milliseconds\n");
        return 2;
    }

    atomic_store_explicit(&received, 0, memory_order_relaxed);
    z_owned_session_t s;
    if (z_open(&s, z_move(config), NULL) < 0) {
        printf("work_sub: unable to open the session\n");
        return 1;
    }
    z_view_keyexpr_t ke;
    if (z_view_keyexpr_from_str(&ke, keyexpr) < 0) {
        printf("work_sub: %s is not a key expression\n", keyexpr);
        return 1;
    }
    z_owned_closure_sample_t callback;
    z_closure(&callback, on_sample, drop_context, NULL);
    if (z_declare_background_subscriber(z_loan(s), z_loan(ke), z_move(callback), NULL) < 0) {
        printf("work_sub: unable to declare the subscriber\n");
        return 1;
    }
    bench_say_ready("work_sub", begin_ns);

    const uint64_t interval_ns = (uint64_t)interval_ms * 1000000ULL;
    for (uint64_t next = bench_now_ns() + interval_ns;; next += interval_ns) {
#if Z_FEATURE_MULTI_THREAD == 1
        bench_sleep_until_ns(next);
#else
        while (bench_now_ns() < next) {
            (void)zp_spin_once(z_loan(s));
        }
#endif
        report();
    }
}

#else
int main(void) {
    printf("work_sub: this zenoh-pico is built without Z_FEATURE_SUBSCRIPTION\n");
    return 1;
}
#endif
