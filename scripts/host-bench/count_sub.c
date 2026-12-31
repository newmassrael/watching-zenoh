// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
// A subscriber that COUNTS what it is delivered, for the no-drop rate search of
// scripts/host-bench/nodrop.py. The upstream throughput subscriber prints a rate every 100 ms and
// nothing when it received nothing in the interval; this one says how many it received in all, so the
// publisher's `sent` can be set against it.
//
// It uses only the zenoh-pico C API the upstream examples use, so the SAME source is built once against
// zenoh-pico and once against libwz_capi_pico (scripts/pico-compare.sh nodrop).
//
//   count_sub -m peer -l ENDPOINT [-k KEY] [-L SECONDS] [-N COUNT] [-a START|- -t SECONDS -g MS [-D COUNT]] [-T NAME]
//
// -N COUNT is how many subscribers it declares on KEY before it says it is ready (1); with 0 it declares none,
// a peer that tells the other session nothing, for a cell that measures the open alone (pico-compare.sh
// opprofile). -D COUNT, with -a, makes it the peer of a cell that measures the declarations a session is told: at
// START it declares COUNT subscribers on KEY, each undeclared as soon as it is declared, and then one on KEY/done
// that it keeps. Each is one Declare on the link, in the order made, so a session that has read the last one has
// read every one before it; KEY is declared as a key expression before it says it is ready, so each subscriber
// names its key by that declaration's id and adds no key expression declaration of its own.
//
// On a multicast group the COUNT subscribers are spread evenly over the -t SECONDS and what ends them is a put on
// KEY/done, not a subscriber: a group holds its sender back by nothing, so a burst could outrun the socket buffer of a
// slow receiver, and a put reaches a member whatever its write filters are told of the group (bench_api.h). Neither
// library declares a key expression to a group at its default, so each subscriber there names KEY whole.
//
// It says it is ready once its subscribers are declared (bench_window.h, the start on readiness): its listener is
// bound by then, so a script starts the publisher that dials it on that line and on no lead of time. On a
// multicast group it says a second line once it heard a member, the publisher:
//
//   count_sub: heard a member of the group <ms> ms after the start of the program
//
// a group takes a member's frames only from a member whose JOIN it heard (bench_api.h, the members), so the
// publisher's own readiness says nothing of this one's, and a script starts the publisher's span on both lines.
// It ends on a line of its standard input, which the script writes once the publisher has ended, and then once
// the publisher's session has left it, up to -L SECONDS (20, past a lease of 10 s, for a close a group lost): a
// session takes a peer's close after everything the peer sent before it, so what it counted is what reached it.
// Its last line is `count_sub received=<n>`.
//
// With -T NAME (BENCH_PROGRAM_TRANSPORT only) its links go over the program's transport, program_transport.h, under
// NAME.
//
// With -a START (an instant on CLOCK_MONOTONIC, in nanoseconds) it counts a window for
// scripts/pico-compare.sh subprofile (scripts/host-bench/bench_window.h): it calls bench_window_open() at
// START less -g MS and bench_window_close() at START + -t SECONDS plus -g MS, and the line adds
// ` in_window=<n>`, what it received between the two. With -a - it reads START from its standard input once it
// is ready (and on a group once it heard the publisher); the end line is the one after it.
//
// Against a library of one thread (Z_FEATURE_MULTI_THREAD 0, the form a build of one task takes) no
// task reads for the program, so the subscriber spins its session until its end itself, with no sleep
// between spins, as upstream's single-threaded examples drive theirs; a sleep would cap the rate it reads.
#define _GNU_SOURCE
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

#include "bench_api.h"
#include "bench_window.h"
#ifdef BENCH_PROGRAM_TRANSPORT
#include "program_transport.h"
#endif

#if Z_FEATURE_SUBSCRIPTION == 1

static _Atomic unsigned long received;

static void on_sample(z_loaned_sample_t *sample, void *context) {
    (void)sample;
    (void)context;
    atomic_fetch_add_explicit(&received, 1, memory_order_relaxed);
}

static void drop_context(void *context) { (void)context; }

// Sleeps until the instant, or, on a library of one thread, whose link nothing else reads meanwhile, spins.
static void wait_until(const z_loaned_session_t *session, uint64_t target_ns) {
#if Z_FEATURE_MULTI_THREAD == 1
    (void)session;
    bench_sleep_until_ns(target_ns);
#else
    while (bench_now_ns() < target_ns) (void)zp_spin_once(session);
#endif
}

// The put that ends a group's declarations (see the header), sent whatever holds the link meanwhile: 0, or -1 with
// the reason printed.
static int put_last(const z_loaned_session_t *session, const z_loaned_keyexpr_t *last) {
#if Z_FEATURE_PUBLICATION == 1
    z_owned_bytes_t payload;
    z_result_t rc = z_bytes_copy_from_str(&payload, "done");
    if (rc == 0) {
        z_put_options_t options;
        z_put_options_default(&options);
        options.congestion_control = Z_CONGESTION_CONTROL_BLOCK;
        rc = z_put(session, last, z_move(payload), &options);
    }
    if (rc < 0) {
        printf("count_sub: unable to put the sample that ends the declarations (%d)\n", (int)rc);
        return -1;
    }
    return 0;
#else
    (void)session;
    (void)last;
    printf("count_sub: a library without publication has no put to end a group's declarations with\n");
    return -1;
#endif
}

// The declarations of -D (see the header), each step_ns after the one before it from start_ns on a group, at once
// where step_ns is 0: 0, or -1 with the reason printed when the library refused one.
static int declare_burst(const z_loaned_session_t *session, const z_loaned_keyexpr_t *declared,
                         const z_loaned_keyexpr_t *last, unsigned long count, uint64_t start_ns, uint64_t step_ns,
                         z_owned_subscriber_t *kept) {
    for (unsigned long i = 0; i < count; i++) {
        if (step_ns != 0) wait_until(session, start_ns + step_ns * i);
        z_owned_closure_sample_t callback;
        z_closure(&callback, on_sample, drop_context, NULL);
        z_owned_subscriber_t sub;
        z_result_t rc = z_declare_subscriber(session, &sub, declared, z_move(callback), NULL);
        if (rc < 0) {
            printf("count_sub: unable to declare subscriber %lu of the burst (%d)\n", i, (int)rc);
            return -1;
        }
        rc = z_undeclare_subscriber(z_move(sub));
        if (rc < 0) {
            printf("count_sub: unable to undeclare subscriber %lu of the burst (%d)\n", i, (int)rc);
            return -1;
        }
    }
    if (step_ns != 0) {
        wait_until(session, start_ns + step_ns * count);
        return put_last(session, last);
    }
    z_owned_closure_sample_t callback;
    z_closure(&callback, on_sample, drop_context, NULL);
    const z_result_t rc = z_declare_subscriber(session, kept, last, z_move(callback), NULL);
    if (rc < 0) {
        printf("count_sub: unable to declare the subscriber that ends the burst (%d)\n", (int)rc);
        return -1;
    }
    return 0;
}

static int usage(void) {
    fprintf(stderr,
            "usage: count_sub -m peer -l ENDPOINT [-k KEY] [-L SECONDS] [-N COUNT] "
            "[-a START|- -t SECONDS -g MS [-D COUNT]] [-T NAME]\n");
    return 2;
}

int main(int argc, char **argv) {
    const uint64_t begin_ns = bench_now_ns();
    const char *keyexpr = "thr";
    unsigned leave_s = 20;
    int on_group = 0;
    uint64_t start_ns = 0;
    int start_on_input = 0;
    unsigned window_s = 0;
    unsigned guard_ms = 0;
    unsigned long subscribers = 1;
    unsigned long burst = 0;
    const char *transport_name = NULL;

    z_owned_config_t config;
    z_config_default(&config);
    int opt;
    while ((opt = getopt(argc, argv, "k:l:m:L:a:t:g:N:D:T:")) != -1) {
        switch (opt) {
            case 'k':
                keyexpr = optarg;
                break;
            case 'l':
                BENCH_CONFIG_INSERT(config, Z_CONFIG_LISTEN_KEY, optarg);
                on_group |= bench_endpoint_is_group(optarg);
                break;
            case 'm':
                BENCH_CONFIG_INSERT(config, Z_CONFIG_MODE_KEY, optarg);
                break;
            case 'L':
                leave_s = (unsigned)strtoul(optarg, NULL, 10);
                break;
            case 'a':
                if (bench_start_is_input(optarg)) {
                    start_on_input = 1;
                    break;
                }
                start_ns = bench_parse_instant(optarg);
                if (start_ns == 0) {
                    fprintf(stderr, "count_sub: -a takes an instant on CLOCK_MONOTONIC in nanoseconds, or -\n");
                    return 2;
                }
                break;
            case 't':
                window_s = (unsigned)strtoul(optarg, NULL, 10);
                break;
            case 'g':
                guard_ms = (unsigned)strtoul(optarg, NULL, 10);
                break;
            case 'N':
                subscribers = strtoul(optarg, NULL, 10);
                break;
            case 'D':
                burst = strtoul(optarg, NULL, 10);
                break;
            case 'T':
                transport_name = optarg;
                break;
            default:
                return usage();
        }
    }
    if (burst != 0 && start_ns == 0 && !start_on_input) return usage();

    atomic_store_explicit(&received, 0, memory_order_relaxed);
    if (transport_name != NULL) {
#ifdef BENCH_PROGRAM_TRANSPORT
        if (pt_attach(&config, transport_name, PT_ROLE_LINKS) != 0) {
            printf("count_sub: unable to attach the program's transport\n");
            return 1;
        }
#else
        printf("count_sub: -T needs a build with BENCH_PROGRAM_TRANSPORT (wz only)\n");
        return 1;
#endif
    }
    z_owned_session_t s;
    if (z_open(&s, z_move(config), NULL) < 0) {
        printf("count_sub: unable to open the session\n");
        return 1;
    }
    z_view_keyexpr_t ke;
    if (z_view_keyexpr_from_str(&ke, keyexpr) < 0) {
        printf("count_sub: %s is not a key expression\n", keyexpr);
        return 1;
    }
    for (unsigned long i = 0; i < subscribers; i++) {
        z_owned_closure_sample_t callback;
        z_closure(&callback, on_sample, drop_context, NULL);
        if (z_declare_background_subscriber(z_loan(s), z_loan(ke), z_move(callback), NULL) < 0) {
            printf("count_sub: unable to declare the subscriber\n");
            return 1;
        }
    }
    z_owned_keyexpr_t declared;
    z_internal_keyexpr_null(&declared);
    z_owned_subscriber_t kept;
    z_internal_subscriber_null(&kept);
    char last[256];
    z_view_keyexpr_t last_ke;
    if (burst != 0) {
        if (z_declare_keyexpr(z_loan(s), &declared, z_loan(ke)) < 0) {
            printf("count_sub: unable to declare %s as a key expression\n", keyexpr);
            return 1;
        }
        if (snprintf(last, sizeof last, "%s/done", keyexpr) >= (int)sizeof last ||
            z_view_keyexpr_from_str(&last_ke, last) < 0) {
            printf("count_sub: %s/done is not a key expression of at most %zu bytes\n", keyexpr, sizeof last - 1);
            return 1;
        }
    }
    bench_say_ready("count_sub", begin_ns);
    if (on_group) bench_await_member("count_sub", z_loan(s), begin_ns);
    if (start_on_input) {
        bench_work_until_line(z_loan(s));
        start_ns = bench_read_start("count_sub", NULL);
        if (start_ns == 0) return 1;
    }

    // One step past the last declaration is left to the put that ends them, inside the window.
    const uint64_t step_ns = on_group ? (uint64_t)window_s * 1000000000ULL / (burst + 1) : 0;
    uint64_t open_ns = 0, close_ns = 0;
    if (start_ns != 0) {
        const uint64_t guard_ns = (uint64_t)guard_ms * 1000000ULL;
        open_ns = start_ns - guard_ns;
        close_ns = start_ns + (uint64_t)window_s * 1000000000ULL + guard_ns;
        if (bench_now_ns() >= open_ns) {
            printf("count_sub: the subscriber was ready after its window was to open\n");
            return 1;
        }
    }
    unsigned long before = 0, in_window = 0;
#if Z_FEATURE_MULTI_THREAD == 1
    if (start_ns != 0) {
        bench_sleep_until_ns(open_ns);
        before = atomic_load_explicit(&received, memory_order_relaxed);
        bench_window_open();
        if (burst != 0) {
            bench_sleep_until_ns(start_ns);
            if (declare_burst(z_loan(s), z_loan(declared), z_loan(last_ke), burst, start_ns, step_ns, &kept) < 0) {
                return 1;
            }
        }
        bench_sleep_until_ns(close_ns);
        bench_window_close();
        in_window = atomic_load_explicit(&received, memory_order_relaxed) - before;
    }
#else
    // The window's edges are read between two spins: the spin in progress at an edge is the only one
    // that may fall on either side of it.
    // The input is asked for its end line only once the window has closed, so the window holds no call of it.
    int window = start_ns != 0 ? 0 : 2;
    int burst_due = burst != 0;
    for (uint64_t now = bench_now_ns();; now = bench_now_ns()) {
        if (window == 2 && bench_end_line_due()) break;
        if (window == 1 && burst_due && now >= start_ns) {
            burst_due = 0;
            if (declare_burst(z_loan(s), z_loan(declared), z_loan(last_ke), burst, start_ns, step_ns, &kept) < 0) {
                return 1;
            }
        }
        if (window == 0 && now >= open_ns) {
            before = atomic_load_explicit(&received, memory_order_relaxed);
            bench_window_open();
            window = 1;
        } else if (window == 1 && now >= close_ns) {
            bench_window_close();
            in_window = atomic_load_explicit(&received, memory_order_relaxed) - before;
            window = 2;
        }
        (void)zp_spin_once(z_loan(s));
    }
#endif
    bench_await_end_line();
    if (!bench_wait_members(z_loan(s), leave_s, 0)) {
        printf("count_sub: the publisher's session was still listed %u s after the end line\n", leave_s);
    }
    printf("count_sub received=%lu", atomic_load_explicit(&received, memory_order_relaxed));
    if (start_ns != 0) printf(" in_window=%lu", in_window);
    printf("\n");
    fflush(stdout);
    if (burst != 0) {
        z_drop(z_move(kept));
        z_drop(z_move(declared));
    }
    z_drop(z_move(s));
#ifdef BENCH_PROGRAM_TRANSPORT
    if (transport_name != NULL) pt_let_go();
#endif
    return 0;
}

#else
int main(void) {
    printf("count_sub: this zenoh-pico is built without Z_FEATURE_SUBSCRIPTION\n");
    return 1;
}
#endif