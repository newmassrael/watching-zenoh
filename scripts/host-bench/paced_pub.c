// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
// A publisher that OFFERS a stated rate, for the no-drop rate search of scripts/host-bench/nodrop.py
// (RFC 2544: the highest rate at which nothing is lost). The upstream throughput example sends as fast
// as it can, which says how fast a side CAN go and not whether the other side keeps up; this one sends
// what it is told to, and says what it actually did.
//
// It uses only the zenoh-pico C API the upstream examples use, so the SAME source is built once against
// zenoh-pico and once against libwz_capi_pico (scripts/pico-compare.sh nodrop).
//
//   paced_pub -m peer (-e ENDPOINT | -l ENDPOINT) -s SIZE -r RATE -t SECONDS [-k KEY] [-K KEYS] [-b] [-d] [-u] [-x]
//             [-a START|-] [-M SECONDS]
//
// The first put waits until the publisher's matching status says a subscriber is known (bench_api.h,
// bench_wait_matching), up to -M SECONDS (10): a put before the subscriber's declaration reached the publisher
// reaches nobody and would count as lost. On a multicast group, whose members a write filter of the default
// build never learns, it waits for a member's JOIN heard instead. A publisher none matched in time says so;
// with -a - it is then not ready and exits 1, otherwise it puts anyway, and the subscriber's count shows what
// was lost.
//
// With -K KEYS (2 to PACED_MAX_KEYS; 1, the default, is KEY alone) it declares a publisher on each of KEY/0 to KEY/KEYS-1 and puts on them in
// turn, one put each, so every message names another declared key than the one before it: the worst shape for
// a receiver that keeps the keys it saw last (zenoh-pico keeps Z_RX_CACHE_SIZE of them), which a subscriber on
// KEY/* receives. The first put waits until each publisher is matched.
//
// -e connects to the subscriber's endpoint; -l listens on one instead, which is how both sides of a multicast
// group are given it (udp/224.0.0.224:PORT#iface=lo: scripts/pico-compare.sh, PICO_CMP_TRANSPORT=multicast).
//
// With -b the puts of one slot are one batch (`zp_batch_start` before them and `zp_batch_stop` after, which
// flushes it), as the upstream throughput example does for its whole run: it is how zenoh-pico reaches its
// highest rate, and the program measured without it says what one put costs and not what the library can
// carry. Both are measured, and the result names which.
//
// Time is cut into slots of one millisecond. In each slot the publisher puts the number of messages that
// make RATE a second (the fraction is carried to the next slot) back to back, then spins until the next
// slot (with -w it sleeps until 50 microseconds before the slot: a run that reads the CPU of the process
// then reads the library's, since the spin is charged to the process and is long when the library is
// faster than the rate). A slot that starts a millisecond or more late is counted in `late_slots`: the
// offered rate was not offered, and the trial does not stand for it. The last line is
//
//   paced_pub sent=<puts that returned 0> failed=<puts that returned an error> elapsed_s=<seconds from the
//   first slot to the end of the last put> late_slots=<n> [open_lead_ms=<n>]
//
// With -a START (an instant on CLOCK_MONOTONIC, in nanoseconds; scripts/host-bench/bench_window.h) the
// first slot is at START rather than as soon as the publisher is ready, so that a subscriber given the
// same instant counts a window around the run; open_lead_ms= says how long before START the session was
// open, and a publisher not ready by START says so and exits 1. With -a - it says it is ready once its
// publisher is declared and reads START from its standard input (bench_window.h, the start on readiness), or the
// line `now`, which begins the span when it is read: the start of a run that counts the whole process and cuts
// no window, given once the subscriber said it heard this publisher on a group.
// -g then keeps the session open past the subscriber's window. A RATE of 0 puts nothing for SECONDS: the idle run.
//
// With -x a SIGTERM or SIGINT ends the run at the next slot and the last line is still printed, followed by
// ` stopped_by=signal`: a caller that stops the publisher when its subscriber is done (scripts/host-bench/mcu_speed.py)
// then reads what it sent. Without it the signal's default ends the process and nothing is printed.
//
// Two switches exist to tell where a loss at the end of a run comes from, and are off in a measurement:
// -g MS waits that long after the last put before anything is closed, and -n leaves the publisher to the
// session's close instead of dropping it first (a dropped publisher sends the undeclare of its key).
//
// The publisher is Z_CONGESTION_CONTROL_BLOCK: a full link slows it down (and shows as an elapsed time
// past the trial and as late slots) and does not drop at the sender, so a message the subscriber never
// counts was lost on the way. With -d it is Z_CONGESTION_CONTROL_DROP, as the upstream throughput example
// sets it: what the sender cannot take it drops and still counts as put, which the subscriber's count
// then shows.
//
// With -u the publisher's reliability is best effort, so a sample larger than a batch reaches its
// subscriber in best-effort fragments; without it, reliable ones. The option is the unstable API's, and a
// build without Z_FEATURE_UNSTABLE_API refuses -u rather than publish reliable under its name.
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

#include "bench_api.h"
#include "bench_window.h"

#if Z_FEATURE_PUBLICATION == 1

#define PACED_MAX_KEYS 64

static void free_with_context(void *ptr, void *context) {
    (void)context;
    z_free(ptr);
}

static volatile sig_atomic_t stop_requested = 0;

static void on_stop(int signo) {
    (void)signo;
    stop_requested = 1;
}

int main(int argc, char **argv) {
    const uint64_t begin_ns = bench_now_ns();
    const char *keyexpr = "thr";
    size_t len = 8;
    double rate = 1000.0;
    unsigned seconds = 3;
    int batching = 0;
    int drop = 0;
    int sleep_wait = 0;
    unsigned grace_ms = 0;
    int keep_publisher = 0;
    int best_effort = 0;
    uint64_t start_ns = 0;
    int start_on_input = 0;
    int at_once = 0;
    unsigned match_s = 10;
    int on_group = 0;
    int stop_on_signal = 0;
    unsigned keys = 1;

    z_owned_config_t config;
    z_config_default(&config);
    int opt;
    while ((opt = getopt(argc, argv, "k:K:e:l:m:s:r:t:g:a:M:bdwnux")) != -1) {
        switch (opt) {
            case 'u':
                best_effort = 1;
                break;
            case 'x':
                stop_on_signal = 1;
                break;
            case 'a':
                if (bench_start_is_input(optarg)) {
                    start_on_input = 1;
                    break;
                }
                start_ns = bench_parse_instant(optarg);
                if (start_ns == 0) {
                    fprintf(stderr, "paced_pub: -a takes an instant on CLOCK_MONOTONIC in nanoseconds, or -\n");
                    return 2;
                }
                break;
            case 'n':
                keep_publisher = 1;
                break;
            case 'M':
                match_s = (unsigned)strtoul(optarg, NULL, 10);
                break;
            case 'g':
                grace_ms = (unsigned)strtoul(optarg, NULL, 10);
                break;
            case 'w':
                sleep_wait = 1;
                break;
            case 'b':
                batching = 1;
                break;
            case 'd':
                drop = 1;
                break;
            case 'k':
                keyexpr = optarg;
                break;
            case 'K':
                keys = (unsigned)strtoul(optarg, NULL, 10);
                if (keys < 1 || keys > PACED_MAX_KEYS) {
                    fprintf(stderr, "paced_pub: -K takes 1 to %d keys\n", PACED_MAX_KEYS);
                    return 2;
                }
                break;
            case 'e':
                BENCH_CONFIG_INSERT(config, Z_CONFIG_CONNECT_KEY, optarg);
                on_group |= bench_endpoint_is_group(optarg);
                break;
            case 'l':
                BENCH_CONFIG_INSERT(config, Z_CONFIG_LISTEN_KEY, optarg);
                on_group |= bench_endpoint_is_group(optarg);
                break;
            case 'm':
                BENCH_CONFIG_INSERT(config, Z_CONFIG_MODE_KEY, optarg);
                break;
            case 's':
                len = (size_t)strtoul(optarg, NULL, 10);
                break;
            case 'r':
                rate = strtod(optarg, NULL);
                break;
            case 't':
                seconds = (unsigned)strtoul(optarg, NULL, 10);
                break;
            default:
                fprintf(stderr, "usage: paced_pub -m peer (-e ENDPOINT | -l ENDPOINT) -s SIZE -r RATE -t SECONDS [-k KEY] [-K KEYS] [-b] [-d] [-w] [-g MS] [-n] [-u] [-x] [-a START|-] [-M SECONDS]\n");
                return 2;
        }
    }

    if (stop_on_signal) {
        struct sigaction action;
        memset(&action, 0, sizeof action);
        action.sa_handler = on_stop;
        sigemptyset(&action.sa_mask);
        sigaction(SIGTERM, &action, NULL);
        sigaction(SIGINT, &action, NULL);
    }

    z_owned_session_t s;
    if (z_open(&s, z_move(config), NULL) < 0) {
        printf("paced_pub: unable to open the session\n");
        return 1;
    }
    const uint64_t opened_ns = bench_now_ns();

    // One key, or KEY/0 to KEY/KEYS-1 (-K): each name stays for the publisher declared on it.
    static char names[PACED_MAX_KEYS][256];
    for (unsigned k = 0; k < keys; k++) {
        int written = keys == 1 ? snprintf(names[k], sizeof names[k], "%s", keyexpr)
                                : snprintf(names[k], sizeof names[k], "%s/%u", keyexpr, k);
        if (written < 0 || (size_t)written >= sizeof names[k]) {
            printf("paced_pub: the key %s is too long\n", keyexpr);
            return 1;
        }
    }
    z_owned_publisher_t pubs[PACED_MAX_KEYS];
    z_publisher_options_t opts;
    z_publisher_options_default(&opts);
    opts.congestion_control = drop ? Z_CONGESTION_CONTROL_DROP : Z_CONGESTION_CONTROL_BLOCK;
    if (best_effort) {
#ifdef Z_FEATURE_UNSTABLE_API
        opts.reliability = Z_RELIABILITY_BEST_EFFORT;
#else
        printf("paced_pub: -u needs a build with Z_FEATURE_UNSTABLE_API (the publisher's reliability)\n");
        return 2;
#endif
    }
    for (unsigned k = 0; k < keys; k++) {
        z_view_keyexpr_t ke;
        if (z_view_keyexpr_from_str(&ke, names[k]) < 0) {
            printf("paced_pub: %s is not a key expression\n", names[k]);
            return 1;
        }
        if (z_declare_publisher(z_loan(s), &pubs[k], z_loan(ke), &opts) < 0) {
            printf("paced_pub: unable to declare the publisher on %s\n", names[k]);
            return 1;
        }
    }
    for (unsigned k = 0; k < keys; k++) {
        switch (bench_wait_matching(z_loan(s), z_loan(pubs[k]), match_s, on_group)) {
            case BENCH_MATCHED:
            case BENCH_MEMBER_HEARD:
                break;
            case BENCH_NO_MATCHING_STATUS:
                printf("paced_pub: the library keeps no matching status, so the first put waits for no subscriber\n");
                break;
            case BENCH_LISTENER_REFUSED:
                printf("paced_pub: the publisher's matching listener was refused\n");
                if (start_on_input) return 1;
                break;
            default:
                if (on_group) {
                    printf("paced_pub: no member of the group was heard in %u s\n", match_s);
                } else {
                    printf("paced_pub: no subscriber matched the publisher on %s in %u s\n", names[k], match_s);
                }
                if (start_on_input) return 1;
                break;
        }
    }

    uint8_t *value = (uint8_t *)z_malloc(len);
    memset(value, 1, len);
    z_owned_bytes_t payload;
    z_bytes_from_buf(&payload, value, len, free_with_context, NULL);
    if (start_on_input) {
        bench_say_ready("paced_pub", begin_ns);
        start_ns = bench_read_start("paced_pub", &at_once);
        if (start_ns == 0) return 1;
    }

    (void)batching;
    const uint64_t slot_ns = 1000000ULL;
    const uint64_t run_ns = (uint64_t)seconds * 1000000000ULL;
    const double per_slot = rate / 1000.0;
    double owed = 0.0;
    unsigned long sent = 0, failed = 0, late = 0;
    unsigned next_key = 0;
    uint64_t slot = 0;
    if (start_ns != 0 && !at_once) {
        const uint64_t ready = bench_now_ns();
        if (ready >= start_ns) {
            printf("paced_pub: ready %llu ms after the start instant\n",
                   (unsigned long long)((ready - start_ns) / 1000000ULL));
            return 1;
        }
        bench_sleep_until_ns(start_ns);
    }
    const uint64_t t0 = start_ns != 0 ? start_ns : bench_now_ns();
    uint64_t end = t0;
    for (;;) {
        uint64_t target = t0 + slot * slot_ns;
        if (target >= t0 + run_ns || stop_requested) break;
        uint64_t now;
        while ((now = bench_now_ns()) < target && !stop_requested) {
            // With -w the wait sleeps until 50 microseconds before the slot and spins only for those,
            // so the CPU the process is charged is the library's and not the pacer's.
            if (sleep_wait && target - now > 100000ULL) {
                struct timespec nap = {0, (long)(target - now - 50000ULL)};
                nanosleep(&nap, NULL);
            }
        }
        if (now - target >= slot_ns) late++;
        owed += per_slot;
        unsigned long n = (unsigned long)owed;
        owed -= (double)n;
#if Z_FEATURE_BATCHING == 1
        if (batching && n > 1) zp_batch_start(z_loan(s));
#endif
        for (unsigned long i = 0; i < n; i++) {
            z_owned_bytes_t p;
            z_bytes_clone(&p, z_loan(payload));
            const unsigned k = next_key;
            next_key = next_key + 1 == keys ? 0 : next_key + 1;
            if (z_publisher_put(z_loan(pubs[k]), z_move(p), NULL) == 0) {
                sent++;
            } else {
                failed++;
            }
        }
#if Z_FEATURE_BATCHING == 1
        if (batching && n > 1) zp_batch_stop(z_loan(s));
#endif
        end = bench_now_ns();
        slot++;
    }
    printf("paced_pub sent=%lu failed=%lu elapsed_s=%.3f late_slots=%lu", sent, failed, (double)(end - t0) / 1e9,
           late);
    if (start_ns != 0 && !at_once) printf(" open_lead_ms=%llu", (unsigned long long)((start_ns - opened_ns) / 1000000ULL));
    if (stop_requested) printf(" stopped_by=signal");
    printf("\n");
    fflush(stdout);

    // A sleep to an instant: a grace that outlasts a subscriber's window runs to seconds, past usleep's range.
    if (grace_ms > 0) bench_sleep_until_ns(bench_now_ns() + (uint64_t)grace_ms * 1000000ULL);
    if (!keep_publisher) {
        for (unsigned k = 0; k < keys; k++) z_drop(z_move(pubs[k]));
    }
    z_drop(z_move(s));
    z_drop(z_move(payload));
    return 0;
}

#else
int main(void) {
    printf("paced_pub: this zenoh-pico is built without Z_FEATURE_PUBLICATION\n");
    return 1;
}
#endif
