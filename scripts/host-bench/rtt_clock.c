// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
// The round trips of upstream's z_ping read in nanoseconds, for the round trip of the parity matrix's C
// families (scripts/host-bench/parity.py, step rtt). z_ping times each round trip with the library's clock
// doors, z_clock_now before its put and z_clock_elapsed_us once the answer woke it, and prints whole
// microseconds, so two libraries a fraction of a microsecond apart print the same figure. This file is
// preloaded (LD_PRELOAD) into z_ping of either arm and stands in front of those two doors: each call is
// handed on to the library, whose answer z_ping prints unchanged, and the shim reads CLOCK_MONOTONIC
// beside it, the clock perf_probe.c times its round trips by, so the same interval is had in nanoseconds.
//
//   cc -O2 -shared -fPIC -I<the zenoh-c headers> -o rtt_clock.so rtt_clock.c
//   RTT_CLOCK_FILE=<file> LD_PRELOAD=rtt_clock.so z_ping ...
//
// <file> receives, for each call of z_clock_elapsed_us in call order, the nanoseconds since the call of
// z_clock_now that made the start it was handed, as one signed 64-bit word in the host's byte order, or -1
// for a start the shim did not see made. z_ping's warm-up asks the time since one start many times and its
// measured loop asks the time since each of its own starts once, after the warm-up, so its round trips are
// the file's last words, one a ping. A start is known by its value, the bytes z_clock_now returned, among
// the last STARTS it made, so the shim assumes nothing of the order of the calls.
//
// Each of the shim's two reads is taken just before the library's own, so the interval it times is the
// one z_ping's figure holds, moved by the few nanoseconds the two calls differ in, the same on both arms.
// The words are kept in a buffer written when it fills and at exit (z_ping returns from main,
// which runs the writer), never inside a round trip. z_ping calls the two doors from its main thread
// alone, and the library's own calls of its clock do not pass through here, so nothing is locked.
//
// Each program the preload reaches truncates the file when it starts: a launcher that executes the
// program (env, taskset, stdbuf) leaves the program's words, not its own.

#define _GNU_SOURCE
#include <dlfcn.h>
#include <fcntl.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

#include "zenoh.h"

enum { STARTS = 16, WORDS = 4096 };

struct start {
    z_clock_t value;
    int64_t ns;
};

static struct start starts[STARTS];
static uint64_t made;
static int64_t words[WORDS];
static size_t held;
static int out = -1;
static z_clock_t (*library_now)(void);
static uint64_t (*library_elapsed_us)(const z_clock_t *);

static int64_t monotonic_ns(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (int64_t)ts.tv_sec * 1000000000 + ts.tv_nsec;
}

static void write_held(void) {
    const char *from = (const char *)words;
    size_t left = held * sizeof words[0];
    while (out >= 0 && left > 0) {
        ssize_t n = write(out, from, left);
        if (n <= 0) {
            break;
        }
        from += n;
        left -= (size_t)n;
    }
    held = 0;
}

__attribute__((constructor)) static void rtt_clock_open(void) {
    library_now = (z_clock_t(*)(void))dlsym(RTLD_NEXT, "z_clock_now");
    library_elapsed_us = (uint64_t(*)(const z_clock_t *))dlsym(RTLD_NEXT, "z_clock_elapsed_us");
    const char *path = getenv("RTT_CLOCK_FILE");
    if (path != NULL) {
        out = open(path, O_WRONLY | O_CREAT | O_TRUNC | O_CLOEXEC, 0644);
    }
}

__attribute__((destructor)) static void rtt_clock_close(void) {
    write_held();
    if (out >= 0) {
        close(out);
        out = -1;
    }
}

// A program that calls a clock door the library does not export would run on a clock no one supplied.
__attribute__((noreturn)) static void refuse_missing(const char *name) {
    fprintf(stderr, "rtt_clock: no %s after the shim to hand the call on to\n", name);
    abort();
}

z_clock_t z_clock_now(void) {
    int64_t ns = monotonic_ns();
    if (library_now == NULL) {
        refuse_missing("z_clock_now");
    }
    z_clock_t value = library_now();
    struct start *slot = &starts[made % STARTS];
    slot->value = value;
    slot->ns = ns;
    made++;
    return value;
}

uint64_t z_clock_elapsed_us(const z_clock_t *time) {
    int64_t now = monotonic_ns();
    if (library_elapsed_us == NULL) {
        refuse_missing("z_clock_elapsed_us");
    }
    int64_t word = -1;
    for (uint64_t back = 1; time != NULL && back <= STARTS && back <= made; back++) {
        const struct start *slot = &starts[(made - back) % STARTS];
        if (memcmp(&slot->value, time, sizeof *time) == 0) {
            word = now - slot->ns;
            break;
        }
    }
    if (held == WORDS) {
        write_held();
    }
    words[held++] = word;
    return library_elapsed_us(time);
}
