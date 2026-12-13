// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
// THE COUNTED WINDOW of a host bench run under callgrind (scripts/pico-compare.sh opprofile and
// subprofile), and the shared instant it is cut around.
//
// What one operation costs is read as the difference of two runs that do it a different number of
// times, over the difference of the numbers. That holds only when everything else the counted process
// executed is the same in both runs, and the same wall time does not make it so: a loop that polls the
// clock executes as many instructions as the host turned it, which is not a function of the time.
// zenoh-pico's executor polls so for the last millisecond or two before each timer is due
// (`vendor/zenoh-pico/src/runtime/background_executor.c` @ `if (zp_clock_elapsed_ms_since(&res.next_wake_up_time, &now) > 1) {`),
// and a session with no peer makes its read task such a timer every 100 ms
// (`vendor/zenoh-pico/src/transport/unicast/read.c` @ `return _z_fut_fn_result_wake_up_after(100);`).
// While a peer is connected the read task waits in the socket and is always the next task, so the loop
// does not run. A receiver that also counts the seconds before its peer connects and after it leaves
// counts tens of millions of those instructions, a different number in each run, and the difference
// lands on the operations. So the receiver counts a WINDOW that lies inside the time both sessions are
// connected and has the same length in every run:
//
//   * the script picks one instant, START, on CLOCK_MONOTONIC (one clock for every process of the host),
//     and gives it to both processes (-a, in nanoseconds, or on standard input with -a -, below);
//   * the sender begins its paced span at START and keeps its session open until after the window ends;
//   * the receiver calls bench_window_open() at START less its guard and bench_window_close() at
//     START + SECONDS plus its guard. Run under callgrind with --zero-before='bench_window_open*' and
//     --dump-before='bench_window_close*', every cost is zeroed at the first and the window's costs are
//     written to a part file of their own (<out file>.<part>) at the second; what the process does after
//     the window goes to the file of its end, which the reading does not use.
//
// Outside callgrind the two functions are two stores, and a run without -a has no window.
//
// THE START ON READINESS (-a -). An instant fixed before the processes run is a guess of how long they
// take to get ready, which a slow host (a process under valgrind on busy CPUs) outruns. With -a - a
// program gets ready first (its session open and whatever its run needs before the instant declared),
// says so in one line,
//
//   <program>: ready to start <ms> ms after the start of the program
//
// (bench_say_ready) and reads the instant from its standard input, one line of digits. A run that counts the
// whole process (strace, perf) cuts no window, and its sender is written the line `now` instead: it begins its
// span when it reads the line (bench_read_start). A receiver says the ready line whether or not it was given
// -a -: its listener is bound and its subscriber declared, which is what a sender that dials it waits for, so
// every run of it starts its sender on that fact and none on a lead of time. On a multicast group it then says
// a second line once it heard a member, the sender (bench_api.h, bench_await_member): a group takes a member's frames
// only from a member whose JOIN it heard, so the sender's own readiness, a member heard by it, says nothing of
// the receiver's, and the script writes the instant or `now` only once both lines came. The script that starts
// the processes of a run (scripts/pico-compare.sh bench_launch_ready) writes it once every one of them said
// so. A receiver keeps its session until a further line on its standard input, or the input's end, which the
// script writes once the sender has ended, and then until the sender's session has left it (bench_wait_members):
// it outlasts the sender by those events and not by a time, and counts what the sender sent before its close. The end is a line and not the input's close because the script holds the FIFO open
// for writing (a line written after its reader ended must not raise SIGPIPE), and the processes it starts
// inherit that descriptor. Standard input is read a byte at a time with read(2), so that no stdio buffer
// holds the end line where poll(2) would not see it.
#ifndef WZ_HOST_BENCH_WINDOW_H
#define WZ_HOST_BENCH_WINDOW_H

#include <errno.h>
#include <poll.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

static inline uint64_t bench_now_ns(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (uint64_t)ts.tv_sec * 1000000000ULL + (uint64_t)ts.tv_nsec;
}

// Sleeps, not spins, so that a counted wait costs one call and not the time it waits.
static inline void bench_sleep_until_ns(uint64_t target_ns) {
    const struct timespec ts = {(time_t)(target_ns / 1000000000ULL), (long)(target_ns % 1000000000ULL)};
    while (clock_nanosleep(CLOCK_MONOTONIC, TIMER_ABSTIME, &ts, NULL) == EINTR) {
    }
}

// The instant of -a: a whole number of nanoseconds on CLOCK_MONOTONIC, or 0 when the text is not one
// (the callers refuse 0).
static inline uint64_t bench_parse_instant(const char *text) {
    char *end = NULL;
    errno = 0;
    const unsigned long long value = strtoull(text, &end, 10);
    if (errno != 0 || end == text || *end != '\0') return 0;
    return (uint64_t)value;
}

// Whether -a was given "-": the instant comes on standard input once the program is ready.
static inline int bench_start_is_input(const char *text) { return strcmp(text, "-") == 0; }

// One byte of standard input: 1, or 0 at its end or on an error other than an interrupted read.
static inline int bench_read_byte(char *byte) {
    for (;;) {
        const ssize_t got = read(STDIN_FILENO, byte, 1);
        if (got == 1) return 1;
        if (got < 0 && errno == EINTR) continue;
        return 0;
    }
}

// One line of standard input, its newline and any carriage return left out and the rest cut to room - 1
// bytes: 0, or -1 when the input ended before any byte of it came.
static inline int bench_read_line(char *line, size_t room) {
    size_t n = 0;
    int got = 0;
    char byte;
    while (bench_read_byte(&byte)) {
        got = 1;
        if (byte == '\n') break;
        if (byte != '\r' && n + 1 < room) line[n++] = byte;
    }
    line[n] = '\0';
    return got ? 0 : -1;
}

// Says the program is ready (the line above), flushed, so a script that reads its output sees it at once.
static inline void bench_say_ready(const char *program, uint64_t begin_ns) {
    printf("%s: ready to start %llu ms after the start of the program\n", program,
           (unsigned long long)((bench_now_ns() - begin_ns) / 1000000ULL));
    fflush(stdout);
}

// The line that starts a run that cuts no window at once, where the program takes it (bench_read_start).
#define BENCH_START_NOW "now"

// Reads the start line: the instant, or, where at_once is given and the line is BENCH_START_NOW, the time it was
// read with *at_once set; 0, with the reason printed, when the input ended before a line came or the line is
// neither.
static inline uint64_t bench_read_start(const char *program, int *at_once) {
    char line[64];
    if (bench_read_line(line, sizeof line) < 0) {
        printf("%s: standard input ended before a start instant came\n", program);
        return 0;
    }
    if (at_once != NULL && strcmp(line, BENCH_START_NOW) == 0) {
        *at_once = 1;
        return bench_now_ns();
    }
    const uint64_t start_ns = bench_parse_instant(line);
    if (start_ns == 0) printf("%s: \"%s\" on standard input is not a start instant\n", program, line);
    return start_ns;
}

// Says the program is ready and reads its start instant (bench_read_start, no line `now`).
static inline uint64_t bench_await_start(const char *program, uint64_t begin_ns) {
    bench_say_ready(program, begin_ns);
    return bench_read_start(program, NULL);
}

// The receiver's end: the next line on standard input, whatever it says, or the input's end.
static inline void bench_await_end_line(void) {
    char byte;
    while (bench_read_byte(&byte) && byte != '\n') {
    }
}

// Whether standard input has a byte or has ended, without waiting: a loop that spins its session asks it
// between spins, and only once its window has closed.
static inline int bench_end_line_due(void) {
    struct pollfd input = {STDIN_FILENO, POLLIN, 0};
    return poll(&input, 1, 0) > 0;
}

// Distinct bodies, so that no identical-code folding gives the two one address and callgrind one name.
__attribute__((unused)) static volatile int bench_window_state;

__attribute__((noinline, unused)) static void bench_window_open(void) { bench_window_state = 1; }

__attribute__((noinline, unused)) static void bench_window_close(void) { bench_window_state = 2; }

#endif
