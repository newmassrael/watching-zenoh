// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
// One program of the host performance matrix (scripts/host-bench/perf_matrix.py, docs/pico-perf-matrix.md),
// in four roles. It uses only the zenoh-pico C API, so the SAME source is built once against zenoh-pico (the
// reference, built as the same build) and once against libwz_capi_pico; built with PERF_PROGRAM_TRANSPORT it
// also carries the session's links over a transport this program supplies (zext_transport_*, zext.h),
// which exists only in wz, and is built only against it.
//
//   perf_probe pong -m peer (-l|-e) ENDPOINT [-b] [-T NAME]
//   perf_probe ping -m peer (-l|-e) ENDPOINT -s SIZE -n PINGS -w WARMUP_MS [-o TIMEOUT_MS] [-b] [-M] [-T NAME]
//                   [-H FILE]
//   perf_probe sub  -m peer (-l|-e) ENDPOINT -w WARMUP_MS -t WINDOW_S [-T NAME]
//   perf_probe pub  -m peer (-l|-e) ENDPOINT -s SIZE -t SECONDS [-r RATE] [-b] [-d] [-M] [-T NAME]
//   perf_probe listen -m peer -l ENDPOINT -k LINKS [-T NAME]
//   perf_probe dial -m peer -e ENDPOINT [-T NAME]
//   perf_probe limit
//
// -l and -e may each be given once and both may be given (a multicast group is a listen on both sides).
//
// ping / pong: the round trip. ping puts SIZE bytes on perf/ping whose first eight bytes are a sequence
// number; pong puts the same payload back on perf/pong; ping waits (spinning, as upstream's z_ping does) for
// the answer that carries its number, up to TIMEOUT_MS (default 100), and counts a round trip that did not
// come back as lost. The first WARMUP_MS are not counted. At the end ping prints, in nanoseconds,
//
//   perf_probe ping round_trips=<n> lost=<n> aborted=<0|1> p50_ns=<..> p90_ns=<..> p99_ns=<..> min_ns=<..>
//     max_ns=<..> mean_ns=<..> all_round_trips=<warm-up and counted> cpu_ns=<process CPU from the first put
//     to the last answer>
//
// (one line), percentiles by nearest rank over the counted round trips, and then puts perf/stop three times.
// pong prints `perf_probe pong answered=<n> cpu_ns=<process CPU from the first ping to the stop>
// stopped_by=<stop|signal>` when the stop arrives, or when it is sent SIGTERM (then the window ends at the
// signal and includes the idle time after the last ping, which the reader does not use). A run that lost more
// than a tenth of the counted round trips stops early with aborted=1. With -H, ping also writes each counted
// round trip to FILE (`write_samples`).
//
// sub / pub: the throughput. pub puts SIZE bytes on perf/thr as fast as the session takes them for SECONDS
// (congestion control BLOCK, or DROP with -d) and prints
//
//   perf_probe pub sent=<puts that returned 0> failed=<n> elapsed_ns=<..> cpu_ns=<process CPU over the loop>
//     start_ns=<..> end_ns=<..> batch_cycles=<windows opened, 0 without -b>
//     lost_match_ns=<when the publisher was first seen to match nothing, 0 for never> matched_at_end=<1|0|-1>
//     peers_at_end=<n> end_marks=<end markers whose put returned 0> rate=<RATE, 0 without -r>
//     late_slots=<slots begun a millisecond or more late, 0 without -r>
//
// With -r RATE pub OFFERS that many puts a second instead of putting as fast as the session takes them: the
// offered load of RFC 2544, which perf_matrix.py asks of a reference that answered success for puts it never
// delivered, to find the highest rate it delivers whole. Time is cut into slots of one millisecond; a slot
// puts the number that makes RATE a second (the fraction carried to the next slot) back to back, in one batch
// window with -b, then waits for the next slot asleep, spinning only for its last PACE_SPIN_NS, so the process
// is charged the library's CPU and not a spin of the whole slot. A slot that starts a millisecond or more late
// is counted, and the slots after it put what was owed. On Windows the sleep is a high-resolution waitable
// timer; a host without one refuses -r.
//
// Before that line pub puts an END MARKER on perf/end, three times 50 ms apart (a datagram transport may lose
// one), whose first eight bytes are its count of puts that returned 0; after it pub keeps its session until it
// is told to stop, so nothing it sent is cut off by its close while the subscriber still reads it.
//
// sub counts what it is handed; from its first sample it waits WARMUP_MS, then reads the count, the payload
// bytes and its process CPU at the start and the end of a WINDOW_S window, and prints
//
//   perf_probe sub received=<n> bytes=<n> window_ns=<..> cpu_ns=<process CPU over the window> start_ns=<..>
//     end_ns=<..> first_ns=<when the first sample was seen>
//
// Every time is CLOCK_MONOTONIC, which both processes read on the one host, so the reader can tell whether
// the subscriber's window lay inside the publisher's loop, and when one side stopped.
//
// then keeps its session until SIGTERM, so the publisher never puts into a peer that has gone. When the first end
// marker reaches it, in its window or after, sub prints
//
//   perf_probe sub end pub_sent=<the count the marker carries> received_before_end=<samples handed to it then>
//
// which on a stream is every put the publisher's library sent before the marker, since the marker follows them
// on the same link; a put that returned 0 and is not among them was not sent. On its way out sub prints
// `perf_probe sub total=<n> last_growth_ns=<..> peers=<n>`: the last time its count was seen
// to grow (looked at every 10 ms) and the peers it lists then. The count is taken by the callback alone (two
// relaxed atomic additions); the window and the growth are read by the main thread, so no clock is read per
// sample.
//
// With -b the batching of zenoh-pico (zp_batch_start / zp_batch_stop) is on. pub puts in cycles of one
// millisecond, each cycle one batch window that is closed, and so flushed, at its end; a batch that fills
// inside a cycle leaves when it fills, as both libraries' transmit paths do. It does not hold one window for
// its whole loop, as upstream's z_pub_thr does: the reference built that way delivered nothing to its
// subscriber after the first moments of a run, with a full batch left on overflow by its own code, and the
// cause is not known; the cycle is the shape scripts/host-bench/paced_pub.c measured both libraries in. ping
// and pong open and close one window around each put, the close flushing it, so a round trip with batching
// on is the cost of the window on the path, not a delay. pub's line then also says batch_cycles=<n>.
//
// The active side (ping, pub) prepares its publisher as upstream's z_pub_thr does: it waits a second after
// the open before declaring it, then up to ten seconds until z_info_peers_zid lists a peer (a group member
// learns another only from its JOIN), and with -M up to ten seconds more until the publisher matches a
// subscriber (z_publisher_get_matching_status). A zenoh-pico publisher sends no put while it knows of no
// subscriber and still returns success, so without the match a throughput loop that starts before the
// subscriber's declaration arrived counts puts that went nowhere. -M is for the transports that carry
// declarations; a group of the pico preset carries none and sends every put.
//
// Built against wz's library (PERF_WZ_ARM, which a build with PERF_PROGRAM_TRANSPORT needs too), the program
// states before its open the counts its roles hold on their session at once, PERF_SESSION_LIMITS, by the
// config key zext.h names (ZEXT_CONFIG_LIMITS_KEY): a session of that library opens its tables at the few
// zenoh-pico's own examples declare and takes no memory after its open, so a role that declares more than the
// few without saying so has its declaration refused. zenoh-pico grows its lists on the heap and is told
// nothing.
//
// -T NAME (PERF_PROGRAM_TRANSPORT only): every link of the session goes over the program's transport, here an
// AF_UNIX stream in the abstract namespace under NAME. A tcp/ listen locator is a listening socket of that
// name, whose accepted streams the program names with zext_transport_accepted; a tcp/ connect locator is a
// stream connected to it. Each link has one thread that reads it and hands the bytes in, and reports a link
// whose send would block writable again; a send never blocks.
//
// Built against a library of zenoh-pico's single-threaded arm (Z_FEATURE_MULTI_THREAD 0: the release's
// single-threaded library, or zenoh-pico built in that arm), the program has no task of the library that
// reads the links, keeps the lease or runs a callback: it steps its session with zp_spin_once, as zenoh-pico's
// own single-threaded examples do in their loops, and every callback runs inside that call on the main thread.
// The roles and the lines they print are the same. Every wait of a role steps the session where the
// multi-threaded build sleeps, ping steps it while it waits for its answer, and pub, which reads nothing,
// steps it once every PUB_STEP_NS of its loop (`step_session`, `idle_ms`, `pub_step`).
//
// On Windows (_WIN32) the same source is built with MSVC against either library by
// scripts/host-bench/windows/perf_matrix.ps1, which runs the matrix there. What differs is only what the
// host gives: the clocks are QueryPerformanceCounter (one clock every process of the host reads alike, as
// CLOCK_MONOTONIC is on Linux) and GetProcessTimes, the options are read by a getopt of this file's own, and
// a role is asked to stop by the named event Local\perf_probe_stop_<pid> where Linux's runner sends SIGTERM.
// -T, the program transport, is Linux's alone.
//
// listen / dial / limit: what a listening session reserves of the host, at its open and once LINKS links are
// up. listen prints, as soon as its session is open and again once it lists LINKS peers,
//
//   perf_probe listen links=<0, then LINKS> vsz_kib=<the address space the process holds> commit_kib=<..>
//                     rss_kib=<..> harness_threads=<n> harness_vsz_kib=<..> harness_commit_kib=<..> [threads=<n>]
//
// and then keeps its session until it is stopped; a listener that lists fewer than LINKS peers within
// PEER_WAIT_MS and a tenth of a second for each link prints `perf_probe listen reached=<n> of=<LINKS>` in place
// of the second line. vsz_kib is VmSize of /proc/self/status on Linux and the regions VirtualQuery finds
// reserved or committed on Windows; commit_kib is what the host charges against its commit limit, VmData on
// Linux (the private writable mappings, which its overcommit accounting counts) and the process's private
// commit (PrivateUsage) on Windows; rss_kib is VmRSS, the working set on Windows. The harness_ words are the
// threads this program runs for the program's transport (its acceptor and a reader for each link) and their
// stacks, which are the harness's and not the library's: the address space of each stack's block (its stack
// and its guard) and the part the host charges for it (the guard is mapped with no access). threads is the
// process's threads, Threads of /proc/self/status, on Linux alone. Each dial is one session that dials ENDPOINT, prints
// `perf_probe dial peers=<n>` once it lists its peer, or after PEER_WAIT_MS, and keeps its session until it is
// stopped: the runner starts LINKS of them. limit opens nothing and prints `perf_probe limit links=<n>`: the
// most peers a session of the library it is built against listens for, its config.h's ZEXT_LIMIT_MAX_FACES
// for wz's library and Z_LISTEN_MAX_CONNECTION_NB for zenoh-pico's, 0 where it states neither.
//
// On both, a role that ran prints as its last line
//
//   perf_probe usage peak_rss_kib=<the peak resident set of this program> <the peak of its address space>
//
// the peak working set on Windows, whose parent reads no rusage of a child, and VmHWM of /proc/self/status
// on Linux. The peak of the address space is the one each host keeps: vsz_peak_kib, VmPeak, on Linux, and
// commit_peak_kib, the peak of the process's private commit (PeakPagefileUsage), on Windows. The runner
// reads that line and not the maxrss of the reaped child: Linux keeps the resident set of the memory a
// process had before its exec as a floor of that maxrss, and a child of a Python runner
// is a copy of the runner until it executes this program, so the reaped figure is at least the runner's.
// VmHWM belongs to the memory exec made new. Linux prints no line when /proc gives no figure, so the
// runner reads none rather than a zero.
//
// PERF_SMAPS=1 (Linux) asks what that resident set is made of (docs/size/win-budget/rss.md, cell R0). Once its
// role has run, before it closes its session, so the session's arena and pools are still mapped, a role
// prints
//
//   perf_probe smaps rollup rss_kib=<..> pss_kib=<..> anonymous_kib=<..> private_dirty_kib=<..>
//     private_clean_kib=<..> shared_clean_kib=<..> shared_dirty_kib=<..>
//
// from /proc/self/smaps_rollup, then one line for each mapping of /proc/self/smaps that holds a resident
// page,
//
//   perf_probe smaps region start=<hex> perms=<rwxp> size_kib=<..> rss_kib=<..> pss_kib=<..>
//     private_dirty_kib=<..> anonymous_kib=<..> name=<the mapping's path or [heap], [stack], ..., empty>
//
// the name last, as the rest of its line, and after each executable mapping of a file the pages of it the
// process holds (/proc/self/pagemap),
//
//   perf_probe smaps pages start=<hex> pages=<n> map=<a hex digit for four pages, lowest first> present=<n>
//
// Every line comes before the last one. Unset, it costs one look at the environment; on Windows it prints
// nothing.
//
// PERF_RESERVE_MAP=1 (Linux) asks what the session's reservation is made of. Before its open (stage start), once
// its session is open (open) and once its role has run, before the close (ran), a role prints one line for each
// mapping VmData counts, resident or not,
//
//   perf_probe map region stage=<start|open|ran> start=<hex> size_kib=<..> rss_kib=<..> name=<as smaps', last>
//
// so the side of a cell that listens is read beside the one that dials, and, in a build whose library answers it,
// one line for each part of what the library says its open and its pools reserve,
//
//   perf_probe map part of=<plan|session|pool> bytes=<..> count=<..> entry=<..> basis=<its limit, or -> name=<..>
//
// Unset, it costs a look at the environment at each stage; on Windows it prints nothing.
//
// Under the heap shim (scripts/host-bench/heap_peak.c, preloaded by perf_matrix.py --heap-shim, Linux), which
// counts the heap blocks the process obtained in the file HEAP_PEAK_FILE names, each role prints after its
// line the blocks obtained in the window its CPU was read over and the messages it counted there:
//
//   perf_probe heap blocks=<blocks obtained in the window> messages=<n>
//
// ping's messages are its round trips warm-up included (all_round_trips), pong's the pings it answered (and
// only when the stop ended it), pub's its puts and sub's the samples of its window. Without the shim it prints
// nothing. Where the shim writes the blocks' sites too (HEAP_SITES_FILE, perf_matrix.py run --heap-sites), a
// role that ran writes the line `m` to that file before the smaps lines are read and the session is closed,
// so the blocks obtained and not given back before it are what the session held as the role ended.
//
// Exit status: 0 when the role ran, 1 when the session or an entity could not be made, 2 for a usage error or
// an option the build does not have.

#define _GNU_SOURCE
#include <errno.h>
#include <signal.h>
#include <stdatomic.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#ifndef _WIN32
#include <fcntl.h>
#include <sys/mman.h>
#include <unistd.h>
#endif

#include "zenoh-pico.h"

#ifdef _WIN32
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>
// After windows.h, which it reads.
#include <psapi.h>
#endif

#ifdef PERF_PROGRAM_TRANSPORT
#ifdef _WIN32
#error "the program transport of perf_probe is an AF_UNIX stream in Linux's abstract namespace; it is not built on Windows"
#endif
#ifndef PERF_WZ_ARM
#error "the program transport is wz's alone, so its build is one against wz's library: define PERF_WZ_ARM too"
#endif
#include <fcntl.h>
#include <poll.h>
#include <pthread.h>
#include <stddef.h>
#include <sys/socket.h>
#include <sys/un.h>
#endif

#ifdef PERF_WZ_ARM
#include "zext.h"
#endif

#if Z_FEATURE_PUBLICATION == 1 && Z_FEATURE_SUBSCRIPTION == 1

// Whether the program steps its session: zenoh-pico's single-threaded arm starts no task of its own.
#if Z_FEATURE_MULTI_THREAD == 0
#define PROGRAM_STEPS 1
#else
#define PROGRAM_STEPS 0
#endif

#define KEY_PING "perf/ping"
#define KEY_PONG "perf/pong"
#define KEY_STOP "perf/stop"
#define KEY_THR "perf/thr"
#define KEY_END "perf/end"
#define END_MARKS 3
#define END_GAP_MS 50
#define SEQ_BYTES 8
#define PEER_WAIT_MS 10000
// What listen waits for each link it is to list, past PEER_WAIT_MS: each dial runs its handshake in turn.
#define LINK_WAIT_MS 100

// What the process holds of the host at one moment (the header's listen line), in KiB; threads -1 where the
// host does not count them for it.
struct reserved {
    unsigned long long vsz_kib;
    unsigned long long commit_kib;
    unsigned long long rss_kib;
    int threads;
};
// The most peers a session of the library this program is built against listens for (the limit role): wz's
// config.h states each limit of its build as ZEXT_LIMIT_<ID>, zenoh-pico's its listener's peers.
#if defined(ZEXT_LIMIT_MAX_FACES)
#define PERF_LISTEN_LIMIT ((unsigned long long)(ZEXT_LIMIT_MAX_FACES))
#elif defined(Z_LISTEN_MAX_CONNECTION_NB)
#define PERF_LISTEN_LIMIT ((unsigned long long)(Z_LISTEN_MAX_CONNECTION_NB))
#else
#define PERF_LISTEN_LIMIT 0ULL
#endif
#define SUB_PREPARE_MS 1000
#define BATCH_CYCLE_NS 1000000ULL
// The end of a paced slot's wait that is spun rather than slept (-r): what a sleep may overrun by.
#define PACE_SPIN_NS 50000ULL
// How often a single-threaded pub steps its session in its loop (`pub_step`): well inside the lease, and
// rarely, since a step may wait on a quiet link for input (zenoh-pico's up to its socket timeout).
#define PUB_STEP_NS 1000000000ULL
// The most one role declares on its session at once, stated to wz's library before the open (PERF_WZ_ARM):
// pong and sub hold two subscribers, ping and pub two publishers, and pong and ping three keys, one for each
// of their entities. Each count is a power of two at most the pico preset's value, the bound the library
// holds a statement to. scripts/host-bench/perf_matrix.py --selftest counts the roles' declarations below
// against it.
#define PERF_SESSION_LIMITS "MAX_SUBSCRIPTIONS=2,MAX_PUBLISHERS=2,MAX_DECLARED_KEYEXPRS=4"

static volatile sig_atomic_t terminated = 0;

#ifdef _WIN32

static uint64_t now_ns(void) {
    static LARGE_INTEGER frequency;
    LARGE_INTEGER count;
    if (frequency.QuadPart == 0) QueryPerformanceFrequency(&frequency);
    QueryPerformanceCounter(&count);
    const uint64_t f = (uint64_t)frequency.QuadPart, c = (uint64_t)count.QuadPart;
    // Split so that the product stays inside 64 bits for any uptime.
    return c / f * 1000000000ULL + c % f * 1000000000ULL / f;
}

// The CPU of every thread of the process, user and kernel, as CLOCK_PROCESS_CPUTIME_ID gives it on Linux.
static uint64_t cpu_ns(void) {
    FILETIME created, exited, kernel, user;
    if (!GetProcessTimes(GetCurrentProcess(), &created, &exited, &kernel, &user)) return 0;
    const uint64_t k = ((uint64_t)kernel.dwHighDateTime << 32) | kernel.dwLowDateTime;
    const uint64_t u = ((uint64_t)user.dwHighDateTime << 32) | user.dwLowDateTime;
    return (k + u) * 100ULL;
}

static void sleep_ms(unsigned ms) { Sleep(ms); }

#ifndef CREATE_WAITABLE_TIMER_HIGH_RESOLUTION
#define CREATE_WAITABLE_TIMER_HIGH_RESOLUTION 0x00000002
#endif

// The timer a paced publisher sleeps on (-r): Sleep's granularity is the system tick, many slots long.
static HANDLE pace_timer = NULL;

static int pace_init(void) {
    pace_timer = CreateWaitableTimerExW(NULL, NULL, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS);
    return pace_timer != NULL ? 0 : -1;
}

static void pace_until(uint64_t target) {
    const uint64_t now = now_ns();
    if (target > now + PACE_SPIN_NS) {
        LARGE_INTEGER due;
        // Negative: relative to now, in units of 100 ns.
        due.QuadPart = -(LONGLONG)((target - now - PACE_SPIN_NS) / 100ULL);
        if (SetWaitableTimer(pace_timer, &due, 0, NULL, NULL, FALSE)) WaitForSingleObject(pace_timer, INFINITE);
    }
    while (now_ns() < target) {
    }
}

// The options as POSIX getopt reads them (a letter, its value in the same word or the next, letters
// grouped in one word), which MSVC's C library does not have.
static char *optarg;
static int optind = 1;

static int getopt(int argc, char *const argv[], const char *spec) {
    static int at = 1;
    if (optind >= argc || argv[optind][0] != '-' || argv[optind][1] == '\0') return -1;
    if (at == 1 && strcmp(argv[optind], "--") == 0) {
        optind++;
        return -1;
    }
    const char letter = argv[optind][at];
    const char *known = letter == ':' ? NULL : strchr(spec, letter);
    if (known != NULL && known[1] == ':') {
        if (argv[optind][at + 1] != '\0') {
            optarg = &argv[optind][at + 1];
        } else if (optind + 1 < argc) {
            optarg = argv[++optind];
        } else {
            known = NULL;
        }
        optind++;
        at = 1;
        return known != NULL ? letter : '?';
    }
    if (argv[optind][++at] == '\0') {
        optind++;
        at = 1;
    }
    return known != NULL ? letter : '?';
}

static DWORD WINAPI wait_for_stop(LPVOID event) {
    if (WaitForSingleObject((HANDLE)event, INFINITE) == WAIT_OBJECT_0) terminated = 1;
    return 0;
}

static BOOL WINAPI on_console(DWORD kind) {
    (void)kind;
    terminated = 1;
    return TRUE;
}

// Windows has no signal one process sends another, so the runner sets the named event
// Local\perf_probe_stop_<pid> where Linux's runner sends SIGTERM, and a thread that waits for it raises
// the flag the roles poll; Ctrl+C at a console does what SIGINT does. 0, or -1 when the event or its
// thread could not be made.
static int watch_for_stop(void) {
    char name[64];
    snprintf(name, sizeof name, "Local\\perf_probe_stop_%lu", (unsigned long)GetCurrentProcessId());
    HANDLE event = CreateEventA(NULL, TRUE, FALSE, name);
    if (event == NULL) return -1;
    HANDLE thread = CreateThread(NULL, 0, wait_for_stop, event, 0, NULL);
    if (thread == NULL) return -1;
    CloseHandle(thread);
    SetConsoleCtrlHandler(on_console, TRUE);
    return 0;
}

static void print_usage(void) {
    PROCESS_MEMORY_COUNTERS counters;
    memset(&counters, 0, sizeof counters);
    counters.cb = sizeof counters;
    unsigned long long kib = 0, commit_kib = 0;
    if (GetProcessMemoryInfo(GetCurrentProcess(), &counters, sizeof counters)) {
        kib = (unsigned long long)(counters.PeakWorkingSetSize / 1024U);
        commit_kib = (unsigned long long)(counters.PeakPagefileUsage / 1024U);
    }
    printf("perf_probe usage peak_rss_kib=%llu commit_peak_kib=%llu\n", kib, commit_kib);
    fflush(stdout);
}

// What the process holds (the header's listen role): the regions VirtualQuery finds reserved or committed, its
// PrivateUsage and its working set; its threads are not counted. 0, or -1 when the counters were not read.
static int reserved_now(struct reserved *now) {
    PROCESS_MEMORY_COUNTERS_EX counters;
    memset(&counters, 0, sizeof counters);
    counters.cb = sizeof counters;
    if (!GetProcessMemoryInfo(GetCurrentProcess(), (PROCESS_MEMORY_COUNTERS *)&counters, sizeof counters)) return -1;
    unsigned long long held = 0;
    MEMORY_BASIC_INFORMATION region;
    const char *at = NULL;
    while (VirtualQuery(at, &region, sizeof region) == sizeof region) {
        if (region.State != MEM_FREE) held += (unsigned long long)region.RegionSize;
        const char *next = (const char *)region.BaseAddress + region.RegionSize;
        if (next <= at) break;
        at = next;
    }
    now->vsz_kib = held / 1024U;
    now->commit_kib = (unsigned long long)(counters.PrivateUsage / 1024U);
    now->rss_kib = (unsigned long long)(counters.WorkingSetSize / 1024U);
    now->threads = -1;
    return 0;
}

// No heap shim is preloaded on Windows: no role counts its blocks.
static void heap_watch(void) {}

static void heap_mark(void) {}

static uint64_t heap_blocks(void) { return 0; }

static void print_heap(uint64_t blocks0, uint64_t blocks1, uint64_t messages) {
    (void)blocks0;
    (void)blocks1;
    (void)messages;
}

#else

static void on_terminate(int signo) {
    (void)signo;
    terminated = 1;
}

static uint64_t now_ns(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (uint64_t)ts.tv_sec * 1000000000ULL + (uint64_t)ts.tv_nsec;
}

static uint64_t cpu_ns(void) {
    struct timespec ts;
    clock_gettime(CLOCK_PROCESS_CPUTIME_ID, &ts);
    return (uint64_t)ts.tv_sec * 1000000000ULL + (uint64_t)ts.tv_nsec;
}

static void sleep_ms(unsigned ms) {
    struct timespec nap = {(time_t)(ms / 1000U), (long)(ms % 1000U) * 1000000L};
    while (nanosleep(&nap, &nap) != 0 && errno == EINTR && !terminated) {
    }
}

static int pace_init(void) { return 0; }

static void pace_until(uint64_t target) {
    const uint64_t now = now_ns();
    if (target > now + PACE_SPIN_NS) {
        const uint64_t nap_ns = target - now - PACE_SPIN_NS;
        struct timespec nap = {(time_t)(nap_ns / 1000000000ULL), (long)(nap_ns % 1000000000ULL)};
        nanosleep(&nap, NULL);
    }
    while (now_ns() < target) {
    }
}

// The number of /proc/self/status whose line starts with `name` (as "VmHWM:"), read by `format` after it, in
// `*value`; 0, or -1 when /proc gives no such line.
static int status_value(const char *name, const char *format, unsigned long long *value) {
    FILE *status = fopen("/proc/self/status", "r");
    if (status == NULL) return -1;
    char line[256];
    const size_t n = strlen(name);
    int found = 0;
    while (!found && fgets(line, sizeof line, status) != NULL) {
        found = strncmp(line, name, n) == 0 && sscanf(line + n, format, value) == 1;
    }
    fclose(status);
    return found ? 0 : -1;
}

// A figure of /proc/self/status in KiB (its " kB" lines), and one that is a count (Threads).
static int status_kib(const char *name, unsigned long long *kib) { return status_value(name, " %llu kB", kib); }
static int status_count(const char *name, unsigned long long *count) { return status_value(name, " %llu", count); }

static void print_usage(void) {
    unsigned long long kib = 0, vsz_kib = 0;
    if (status_kib("VmHWM:", &kib) != 0 || status_kib("VmPeak:", &vsz_kib) != 0) return;
    printf("perf_probe usage peak_rss_kib=%llu vsz_peak_kib=%llu\n", kib, vsz_kib);
    fflush(stdout);
}

// What the process holds (the header's listen role): VmSize, VmData, VmRSS and its Threads. 0, or -1 when /proc
// gives one of them no figure.
static int reserved_now(struct reserved *now) {
    unsigned long long threads = 0;
    if (status_kib("VmSize:", &now->vsz_kib) != 0 || status_kib("VmData:", &now->commit_kib) != 0
        || status_kib("VmRSS:", &now->rss_kib) != 0 || status_count("Threads:", &threads) != 0) {
        return -1;
    }
    now->threads = (int)threads;
    return 0;
}

// The heap shim's figures (heap_peak.c), mapped shared from the file HEAP_PEAK_FILE names: the peak, then the
// blocks the program obtained since it started. NULL where no shim counts.
static const _Atomic int64_t *heap_figures = NULL;
// The shim's record of the blocks' sites, opened to append the mark; -1 where none is written.
static int heap_sites = -1;

// Map the shim's figures once, before a role's window, so the role reads its blocks at each end of it. The
// shim made the file before main ran, as the program started.
static void heap_watch(void) {
    const char *sites = getenv("HEAP_SITES_FILE");
    if (sites != NULL && *sites != '\0') heap_sites = open(sites, O_WRONLY | O_APPEND | O_CLOEXEC);
    const char *path = getenv("HEAP_PEAK_FILE");
    if (path == NULL || *path == '\0') return;
    const int fd = open(path, O_RDONLY | O_CLOEXEC);
    if (fd < 0) return;
    void *page = mmap(NULL, 2 * sizeof(int64_t), PROT_READ, MAP_SHARED, fd, 0);
    close(fd);
    if (page != MAP_FAILED) heap_figures = page;
}

// Where the role ended, among the sites of the blocks (`heap_watch`).
static void heap_mark(void) {
    if (heap_sites >= 0) (void)!write(heap_sites, "m\n", 2);
}

// The blocks the program obtained so far, 0 where no shim counts.
static uint64_t heap_blocks(void) {
    return heap_figures == NULL ? 0 : (uint64_t)atomic_load_explicit(&heap_figures[1], memory_order_relaxed);
}

// The blocks a role's window obtained beside the messages it counted there, where a shim counts them.
static void print_heap(uint64_t blocks0, uint64_t blocks1, uint64_t messages) {
    if (heap_figures == NULL) return;
    printf("perf_probe heap blocks=%llu messages=%llu\n", (unsigned long long)(blocks1 - blocks0),
           (unsigned long long)messages);
    fflush(stdout);
}

// The fields of one mapping of /proc/self/smaps, or of the rollup, that a smaps line prints, in KiB.
struct smaps_fields {
    unsigned long long size, rss, pss, private_dirty, private_clean, shared_clean, shared_dirty, anonymous;
};

// Reads one "Name: <n> kB" line of smaps into the field it names; 0 when the line is no such field.
static int smaps_field(const char *line, struct smaps_fields *f) {
    static const struct {
        const char *name;
        size_t at;
    } known[] = {
        {"Size:", offsetof(struct smaps_fields, size)},
        {"Rss:", offsetof(struct smaps_fields, rss)},
        {"Pss:", offsetof(struct smaps_fields, pss)},
        {"Private_Dirty:", offsetof(struct smaps_fields, private_dirty)},
        {"Private_Clean:", offsetof(struct smaps_fields, private_clean)},
        {"Shared_Clean:", offsetof(struct smaps_fields, shared_clean)},
        {"Shared_Dirty:", offsetof(struct smaps_fields, shared_dirty)},
        {"Anonymous:", offsetof(struct smaps_fields, anonymous)},
    };
    for (size_t i = 0; i < sizeof known / sizeof known[0]; i++) {
        const size_t n = strlen(known[i].name);
        if (strncmp(line, known[i].name, n) == 0) {
            unsigned long long kib = 0;
            if (sscanf(line + n, " %llu kB", &kib) != 1) return 0;
            *(unsigned long long *)((char *)f + known[i].at) = kib;
            return 1;
        }
    }
    return 0;
}

// Reads a line of smaps whole into `line`, dropping what does not fit (a path longer than the buffer), so
// the rest of a long line is never read as a line of its own. 0 at the end of the file.
static int smaps_line(FILE *in, char *line, size_t size) {
    if (fgets(line, (int)size, in) == NULL) return 0;
    size_t n = strlen(line);
    if (n > 0 && line[n - 1] == '\n') {
        line[n - 1] = '\0';
        return 1;
    }
    int c;
    while ((c = fgetc(in)) != EOF && c != '\n') {
    }
    return 1;
}

// Which pages of an executable mapping are in the process's page table, from /proc/self/pagemap (bit 63 of
// each page's entry, which needs no privilege), as one hex digit for four pages, the lowest page in the
// lowest bit of the first digit: the pages of a library's code its run holds (docs/size/win-budget/rss.md, R3).
static void print_pages(int pagemap, unsigned long long start, unsigned long long end) {
    const long page = sysconf(_SC_PAGESIZE);
    if (pagemap < 0 || page <= 0 || end <= start) return;
    const unsigned long long pages = (end - start) / (unsigned long long)page;
    unsigned long long present = 0;
    printf("perf_probe smaps pages start=%llx pages=%llu map=", start, pages);
    for (unsigned long long at = 0; at < pages; at += 4) {
        unsigned digit = 0;
        for (unsigned bit = 0; bit < 4 && at + bit < pages; bit++) {
            uint64_t entry = 0;
            const off_t offset = (off_t)((start / (unsigned long long)page + at + bit) * sizeof entry);
            if (pread(pagemap, &entry, sizeof entry, offset) == (ssize_t)sizeof entry && (entry >> 63) != 0) {
                digit |= 1U << bit;
                present++;
            }
        }
        putchar("0123456789abcdef"[digit]);
    }
    printf(" present=%llu\n", present);
}

// What each mapping of /proc/self/smaps is handed to (`walk_smaps`), with what the walk was given.
typedef void smaps_region_fn(const void *given, unsigned long long start, unsigned long long end, const char *perms,
                             const struct smaps_fields *f, const char *name);

static void print_region(const void *given, unsigned long long start, unsigned long long end, const char *perms,
                         const struct smaps_fields *f, const char *name) {
    const int pagemap = *(const int *)given;
    if (f->rss == 0) return;
    printf("perf_probe smaps region start=%llx perms=%s size_kib=%llu rss_kib=%llu pss_kib=%llu "
           "private_dirty_kib=%llu anonymous_kib=%llu name=%s\n",
           start, perms, f->size, f->rss, f->pss, f->private_dirty, f->anonymous, name);
    if (perms[2] == 'x' && name[0] == '/') print_pages(pagemap, start, end);
}

// Hands each mapping of the process to `region`, in the order of their addresses.
static void walk_smaps(smaps_region_fn *region, const void *given) {
    char line[1024];
    FILE *maps = fopen("/proc/self/smaps", "r");
    if (maps == NULL) return;
    struct smaps_fields f;
    memset(&f, 0, sizeof f);
    char name[sizeof line] = "";
    char perms[8] = "";
    unsigned long long start = 0, end = 0;
    int open_region = 0;
    while (smaps_line(maps, line, sizeof line)) {
        unsigned long long from = 0, to = 0;
        char mode[8];
        int consumed = 0;
        // A mapping's header: "<from>-<to> <perms> <offset> <dev> <inode> [<name>]".
        if (sscanf(line, "%llx-%llx %7s %*s %*s %*s %n", &from, &to, mode, &consumed) == 3 && consumed > 0) {
            if (open_region) region(given, start, end, perms, &f, name);
            memset(&f, 0, sizeof f);
            start = from;
            end = to;
            snprintf(perms, sizeof perms, "%s", mode);
            snprintf(name, sizeof name, "%s", line + consumed);
            open_region = 1;
        } else if (open_region) {
            smaps_field(line, &f);
        }
    }
    if (open_region) region(given, start, end, perms, &f, name);
    fclose(maps);
}

static int asked_for(const char *variable) {
    const char *asked = getenv(variable);
    return asked != NULL && strcmp(asked, "1") == 0;
}

// What the resident set is made of, when PERF_SMAPS=1 asks (the header of this file).
static void print_smaps(void) {
    if (!asked_for("PERF_SMAPS")) return;
    char line[1024];
    FILE *rollup = fopen("/proc/self/smaps_rollup", "r");
    if (rollup != NULL) {
        struct smaps_fields f;
        memset(&f, 0, sizeof f);
        while (smaps_line(rollup, line, sizeof line)) smaps_field(line, &f);
        fclose(rollup);
        printf("perf_probe smaps rollup rss_kib=%llu pss_kib=%llu anonymous_kib=%llu private_dirty_kib=%llu "
               "private_clean_kib=%llu shared_clean_kib=%llu shared_dirty_kib=%llu\n",
               f.rss, f.pss, f.anonymous, f.private_dirty, f.private_clean, f.shared_clean, f.shared_dirty);
    }
    const int pagemap = open("/proc/self/pagemap", O_RDONLY);
    walk_smaps(print_region, &pagemap);
    if (pagemap >= 0) close(pagemap);
    fflush(stdout);
}

// A mapping the host counts in VmData (the private writable ones, the main thread's stack left out), resident or not.
static void print_mapping(const void *given, unsigned long long start, unsigned long long end, const char *perms,
                          const struct smaps_fields *f, const char *name) {
    (void)end;
    if (perms[1] != 'w' || perms[3] != 'p' || strcmp(name, "[stack]") == 0) return;
    printf("perf_probe map region stage=%s start=%llx size_kib=%llu rss_kib=%llu name=%s\n", (const char *)given,
           start, f->size, f->rss, name);
}

// What the process reserves by mapping at `stage`, when PERF_RESERVE_MAP=1 asks (the header of this file).
static void print_map(const char *stage) {
    if (!asked_for("PERF_RESERVE_MAP")) return;
    walk_smaps(print_mapping, stage);
    fflush(stdout);
}

// Whether the library answers what it reserves part by part: zenoh-pico does not, nor a wz build without these.
#if defined(PERF_WZ_ARM) && ((defined(ZEXT_FEATURE_CONFIG_PLAN) && ZEXT_FEATURE_CONFIG_PLAN == 1) \
                             || (defined(ZEXT_FEATURE_SESSION_MEMORY) && ZEXT_FEATURE_SESSION_MEMORY == 1) \
                             || (defined(ZEXT_FEATURE_OBJECT_POOL) && ZEXT_FEATURE_OBJECT_POOL == 1))
// One part of what wz's library says it reserves, its name last.
static void print_part(const char *of, size_t bytes, size_t count, size_t entry, const char *basis, const char *name) {
    printf("perf_probe map part of=%s bytes=%zu count=%zu entry=%zu basis=%s name=%s\n", of, bytes, count, entry,
           basis == NULL || *basis == '\0' ? "-" : basis, name);
}
#endif

// What the open of `config` reserves by the library's own word, read before the open takes the config.
static void print_plan(const z_loaned_config_t *config) {
    (void)config;
#if defined(PERF_WZ_ARM) && defined(ZEXT_FEATURE_CONFIG_PLAN) && ZEXT_FEATURE_CONFIG_PLAN == 1
    if (!asked_for("PERF_RESERVE_MAP")) return;
    zext_config_plan_t plan;
    memset(&plan, 0, sizeof plan);
    plan.struct_size = sizeof plan;
    if (zext_config_get_plan(config, &plan) != Z_OK) return;
    print_part("plan", plan.session_bytes, 1, plan.session_bytes, NULL, "the session's block");
    print_part("plan", plan.object_pool_bytes, 1, plan.object_pool_bytes, NULL, "the process's object pools");
    fflush(stdout);
#endif
}

// What `session` and the process's pools reserve, part by part, by the library's own word.
static void print_parts(const z_loaned_session_t *session) {
    (void)session;
    if (!asked_for("PERF_RESERVE_MAP")) return;
#if defined(PERF_WZ_ARM) && defined(ZEXT_FEATURE_SESSION_MEMORY) && ZEXT_FEATURE_SESSION_MEMORY == 1
    zext_session_memory_t held;
    memset(&held, 0, sizeof held);
    held.struct_size = sizeof held;
    if (zext_session_get_memory(session, &held) == Z_OK) {
        for (size_t index = 0; index < held.rows; index++) {
            zext_session_memory_row_t row;
            memset(&row, 0, sizeof row);
            row.struct_size = sizeof row;
            if (zext_session_get_memory_row(session, index, &row) != Z_OK || !row.bounded) continue;
            print_part("session", row.total_bytes, row.count, row.entry_bytes, row.basis, row.part);
        }
    }
#endif
#if defined(PERF_WZ_ARM) && defined(ZEXT_FEATURE_OBJECT_POOL) && ZEXT_FEATURE_OBJECT_POOL == 1
    static const struct {
        size_t kind;
        const char *name;
    } kinds[] = {
        {ZEXT_OBJECT_POOL_KIND_SAMPLE, "samples"},
        {ZEXT_OBJECT_POOL_KIND_REPLY, "replies"},
        {ZEXT_OBJECT_POOL_KIND_QUERY, "queries"},
        {ZEXT_OBJECT_POOL_KIND_CONFIG, "configs"},
        {ZEXT_OBJECT_POOL_KIND_HELLO, "hellos"},
        {ZEXT_OBJECT_POOL_KIND_KEYEXPR, "key expressions"},
        {ZEXT_OBJECT_POOL_KIND_ENCODING, "encodings"},
        {ZEXT_OBJECT_POOL_KIND_GET, "gets"},
        {ZEXT_OBJECT_POOL_KIND_LIVELINESS_GET, "liveliness gets"},
        {ZEXT_OBJECT_POOL_KIND_ADVANCED_PUBLISHER, "advanced publishers"},
        {ZEXT_OBJECT_POOL_KIND_ADVANCED_SUBSCRIBER, "advanced subscribers"},
        {ZEXT_OBJECT_POOL_KIND_WRITER, "writers"},
        {ZEXT_OBJECT_POOL_KIND_SMALL_PAYLOAD_BLOCK, "small payload blocks"},
        {ZEXT_OBJECT_POOL_KIND_MEDIUM_PAYLOAD_BLOCK, "medium payload blocks"},
        {ZEXT_OBJECT_POOL_KIND_LARGE_PAYLOAD_BLOCK, "large payload blocks"},
    };
    for (size_t at = 0; at < sizeof kinds / sizeof kinds[0]; at++) {
        zext_object_pool_kind_t pool;
        memset(&pool, 0, sizeof pool);
        pool.struct_size = sizeof pool;
        if (zext_object_pool_get_kind(kinds[at].kind, &pool) != Z_OK) continue;
        print_part("pool", pool.bytes, pool.slots, pool.slot_bytes, NULL, kinds[at].name);
    }
#endif
    fflush(stdout);
}

#endif

// ---------------------------------------------------------------------------------------------------------
// The drive of the session.
// ---------------------------------------------------------------------------------------------------------

#if PROGRAM_STEPS
// The session the roles step, from its open until its close.
static const z_loaned_session_t *stepped_session = NULL;
#endif

// One step of the session in zenoh-pico's single-threaded arm: zp_spin_once runs one of its tasks (a read,
// the lease, a keep-alive, an accept) and the callbacks of what it read, as upstream's single-threaded
// examples step theirs (`vendor/zenoh-pico/examples/unix/c11/z_sub_st.c` @ `zp_spin_once(z_loan(s));`).
// A runtime that answers it is idle until its next task is due is left alone for a millisecond. Nothing
// in the multi-threaded arm, whose tasks run on their own.
static void step_session(void) {
#if PROGRAM_STEPS
    if (stepped_session != NULL && !zp_spin_once(stepped_session)) sleep_ms(1);
#endif
}

// A wait of about `ms` milliseconds a role makes while its session works: a sleep in the multi-threaded arm,
// and in the single-threaded one steps of the session, at least one, until the time is up or the role is
// stopped.
static void idle_ms(unsigned ms) {
#if PROGRAM_STEPS
    const uint64_t until = now_ns() + (uint64_t)ms * 1000000ULL;
    do {
        step_session();
    } while (!terminated && now_ns() < until);
#else
    sleep_ms(ms);
#endif
}

// pub's step in its loop: once `*next` is past, one step, and the next PUB_STEP_NS later. pub puts and reads
// nothing, so it steps only to read its peer's keep-alives and keep the lease. Nothing in the multi-threaded
// arm.
static void pub_step(uint64_t *next) {
#if PROGRAM_STEPS
    const uint64_t now = now_ns();
    if (now < *next) return;
    step_session();
    *next = now + PUB_STEP_NS;
#else
    (void)next;
#endif
}

// PERF_PROBE_TRACE=1 asks for one stderr line before and after each step of the teardown, on the clock the
// round trips are timed by, so a role that stops between its result line and its last line says which call
// it stopped in. Off, it costs one look at the environment.
static int tracing = -1;
static const char *trace_role = "?";

static int trace_asked(void) {
#ifdef _WIN32
    char value[8];
    const DWORD n = GetEnvironmentVariableA("PERF_PROBE_TRACE", value, sizeof value);
    return n == 1 && value[0] == '1';
#else
    const char *value = getenv("PERF_PROBE_TRACE");
    return value != NULL && strcmp(value, "1") == 0;
#endif
}

static void trace(const char *step) {
    if (tracing < 0) tracing = trace_asked();
    if (!tracing) return;
    fprintf(stderr, "perf_probe trace %s t_ns=%llu %s\n", trace_role, (unsigned long long)now_ns(), step);
    fflush(stderr);
}

static void trace_rc(const char *step, int rc) {
    if (tracing < 0) tracing = trace_asked();
    if (!tracing) return;
    fprintf(stderr, "perf_probe trace %s t_ns=%llu %s rc=%d\n", trace_role, (unsigned long long)now_ns(), step, rc);
    fflush(stderr);
}

// The last line a traced process writes: the C runtime runs it once main has returned, before the process
// lets go of the libraries it loaded.
static void trace_exit(void) { trace("exit"); }

static void drop_nothing(void *context) { (void)context; }

// ---------------------------------------------------------------------------------------------------------
// The program's transport: an AF_UNIX stream in the abstract namespace, one reading thread per link.
// ---------------------------------------------------------------------------------------------------------

#ifdef PERF_PROGRAM_TRANSPORT

// The links a session holds at once: PT_ROLE_LINKS for a role of a cell's two sides, PT_MAX_LINKS for listen,
// which a cell asks to hold as many as its library admits. The table past a session's own slots is never read.
#define PT_ROLE_LINKS 8
#define PT_MAX_LINKS 1024
#define PT_READ_BYTES 65536

struct pt_link {
    int used;
    zext_link_t link;
    int fd;
    int wake[2];
    pthread_t reader;
    int reader_started;
    _Atomic int want_write;
    _Atomic int closing;
    pthread_mutex_t lock;
    pthread_cond_t drained_cond;
    int drained;
    size_t chunk;  // the longest call handed in: the reading buffer's length until one is too long
};

// Apart from `pt`, which is initialised, so the slots no session uses take no page of the program's file.
static struct pt_link pt_links[PT_MAX_LINKS];

static struct {
    pthread_mutex_t lock;
    zext_owned_transport_t transport;
    const char *name;
    int listen_fd;
    zext_link_t listener;
    pthread_t acceptor;
    int acceptor_started;
    unsigned accepted;
    // The slots of `links` this session uses, set before its open.
    unsigned slots;
    struct pt_link *links;
} pt = {.lock = PTHREAD_MUTEX_INITIALIZER, .listen_fd = -1, .slots = PT_ROLE_LINKS, .links = pt_links};

static const zext_loaned_transport_t *pt_loan(void) { return zext_transport_loan(&pt.transport); }

static socklen_t pt_address(struct sockaddr_un *addr) {
    memset(addr, 0, sizeof *addr);
    addr->sun_family = AF_UNIX;
    size_t n = strlen(pt.name);
    if (n > sizeof addr->sun_path - 1) n = sizeof addr->sun_path - 1;
    // sun_path[0] stays NUL: the abstract namespace, so the name is no file and needs no cleanup.
    memcpy(addr->sun_path + 1, pt.name, n);
    return (socklen_t)(offsetof(struct sockaddr_un, sun_path) + 1 + n);
}

static struct pt_link *pt_find(zext_link_t link) {
    struct pt_link *found = NULL;
    pthread_mutex_lock(&pt.lock);
    for (unsigned i = 0; i < pt.slots; i++) {
        if (pt.links[i].used && pt.links[i].link == link) {
            found = &pt.links[i];
            break;
        }
    }
    pthread_mutex_unlock(&pt.lock);
    return found;
}

static void pt_wake(struct pt_link *l) {
    const char byte = 1;
    ssize_t ignored = write(l->wake[1], &byte, 1);
    (void)ignored;
}

// Hand `len` bytes of `l` in; past the receive bound, wait for the transport's drained (or a 10 ms tick,
// as a program that gives no drained would retry) and hand the same bytes in again. A call longer than the
// link can ever hold is refused with Z_EINVAL and takes nothing (zext/transport.h, THE RECEIVE BOUND): the bound is
// the build's APP_LINK_QUEUE_BYTES, 2050 bytes in zenoh-pico's preset, which no call tells the program, so
// the bytes go again in calls of half the length, and the link keeps the length that was taken. 0 while the
// link lives; -1 when it is closing, or when the transport refused the bytes otherwise, which is said.
static int pt_hand_in(struct pt_link *l, const uint8_t *data, size_t len) {
    while (len > 0) {
        const size_t part = len < l->chunk ? len : l->chunk;
        z_result_t rc = zext_transport_received(pt_loan(), l->link, data, part, NULL);
        if (rc == Z_OK) {
            data += part;
            len -= part;
            continue;
        }
        if (rc == Z_EINVAL && part > 1) {
            l->chunk = part / 2;
            continue;
        }
        if (rc != ZEXT_ERR_LINK_FULL) {
            if (!atomic_load(&l->closing)) {
                fprintf(stderr, "perf_probe: the transport refused %zu byte(s) of a link with %d\n", part, (int)rc);
            }
            return -1;
        }
        pthread_mutex_lock(&l->lock);
        if (!l->drained && !atomic_load(&l->closing)) {
            struct timespec until;
            clock_gettime(CLOCK_REALTIME, &until);
            until.tv_nsec += 10000000L;
            if (until.tv_nsec >= 1000000000L) {
                until.tv_sec += 1;
                until.tv_nsec -= 1000000000L;
            }
            pthread_cond_timedwait(&l->drained_cond, &l->lock, &until);
        }
        l->drained = 0;
        pthread_mutex_unlock(&l->lock);
        if (atomic_load(&l->closing)) return -1;
    }
    return 0;
}


static void *pt_read(void *arg) {
    struct pt_link *l = arg;
    static _Thread_local uint8_t buf[PT_READ_BYTES];
    for (;;) {
        struct pollfd fds[2] = {
            {l->fd, (short)(POLLIN | (atomic_load(&l->want_write) ? POLLOUT : 0)), 0},
            {l->wake[0], POLLIN, 0},
        };
        if (poll(fds, 2, -1) < 0) {
            if (errno == EINTR) continue;
            break;
        }
        if (fds[1].revents & POLLIN) {
            char sink[64];
            while (read(l->wake[0], sink, sizeof sink) > 0) {
            }
        }
        if (atomic_load(&l->closing)) break;
        if ((fds[0].revents & POLLOUT) && atomic_exchange(&l->want_write, 0)) {
            zext_transport_event(pt_loan(), l->link, ZEXT_LINK_EVENT_WRITABLE);
        }
        if (fds[0].revents & (POLLIN | POLLHUP | POLLERR)) {
            ssize_t n = recv(l->fd, buf, sizeof buf, MSG_DONTWAIT);
            if (n > 0) {
                if (pt_hand_in(l, buf, (size_t)n) != 0) {
                    // Bytes the session did not take leave the stream cut: it hears the link go.
                    if (!atomic_load(&l->closing)) zext_transport_event(pt_loan(), l->link, ZEXT_LINK_EVENT_CLOSED);
                    break;
                }
            } else if (n == 0 || (errno != EAGAIN && errno != EWOULDBLOCK && errno != EINTR)) {
                // The other end went: the session hears it as a socket the peer closed.
                if (!atomic_load(&l->closing)) zext_transport_event(pt_loan(), l->link, ZEXT_LINK_EVENT_CLOSED);
                break;
            }
        }
    }
    return NULL;
}

// A slot for `link` over `fd`, its reading thread started. 0, or -1 when the table is full.
static int pt_add(zext_link_t link, int fd) {
    struct pt_link *l = NULL;
    pthread_mutex_lock(&pt.lock);
    for (unsigned i = 0; i < pt.slots; i++) {
        if (!pt.links[i].used) {
            l = &pt.links[i];
            break;
        }
    }
    if (l == NULL || pipe2(l->wake, O_NONBLOCK | O_CLOEXEC) != 0) {
        pthread_mutex_unlock(&pt.lock);
        return -1;
    }
    l->used = 1;
    l->link = link;
    l->fd = fd;
    l->drained = 0;
    l->chunk = PT_READ_BYTES;
    l->reader_started = 0;
    atomic_store(&l->want_write, 0);
    atomic_store(&l->closing, 0);
    pthread_mutex_init(&l->lock, NULL);
    pthread_cond_init(&l->drained_cond, NULL);
    // Created under the table's lock, so pt_threads never sees a reader running that the slot does not name.
    const int created = pthread_create(&l->reader, NULL, pt_read, l) == 0;
    l->reader_started = created;
    pthread_mutex_unlock(&pt.lock);
    if (created) return 0;
    // No thread to read it: the slot goes back and the caller closes the stream.
    pthread_mutex_destroy(&l->lock);
    pthread_cond_destroy(&l->drained_cond);
    close(l->wake[0]);
    close(l->wake[1]);
    pthread_mutex_lock(&pt.lock);
    l->used = 0;
    pthread_mutex_unlock(&pt.lock);
    return -1;
}

static void *pt_accept(void *arg) {
    (void)arg;
    for (;;) {
        int fd = accept4(pt.listen_fd, NULL, NULL, SOCK_CLOEXEC);
        if (fd < 0) {
            if (errno == EINTR) continue;
            return NULL;  // the listener was shut down
        }
        char remote[64];
        pthread_mutex_lock(&pt.lock);
        unsigned n = ++pt.accepted;
        zext_link_t listener = pt.listener;
        pthread_mutex_unlock(&pt.lock);
        // A synthetic address per stream (TEST-NET-1): the session tells accepted streams apart by it.
        snprintf(remote, sizeof remote, "tcp/192.0.2.2:%u", 40000U + n);
        zext_link_t link = 0;
        if (zext_transport_accepted(pt_loan(), listener, remote, &link) != Z_OK || pt_add(link, fd) != 0) {
            close(fd);
        }
    }
}

static zext_link_result_t pt_open(void *context, zext_link_t link, zext_link_kind_t kind,
                                    const char *locator) {
    (void)context;
    (void)locator;
    struct sockaddr_un addr;
    socklen_t len = pt_address(&addr);
    if (kind == ZEXT_LINK_STREAM_LISTEN) {
        int fd = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0);
        if (fd < 0) return ZEXT_LINK_FAILED;
        if (bind(fd, (struct sockaddr *)&addr, len) != 0 || listen(fd, (int)pt.slots) != 0) {
            close(fd);
            return ZEXT_LINK_FAILED;
        }
        pthread_mutex_lock(&pt.lock);
        pt.listen_fd = fd;
        pt.listener = link;
        // Created under the table's lock, as a link's reader is (pt_add).
        pt.acceptor_started = pthread_create(&pt.acceptor, NULL, pt_accept, NULL) == 0;
        const int accepting = pt.acceptor_started;
        pthread_mutex_unlock(&pt.lock);
        return accepting ? ZEXT_LINK_OK : ZEXT_LINK_FAILED;
    }
    if (kind == ZEXT_LINK_STREAM_DIAL) {
        int fd = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0);
        if (fd < 0) return ZEXT_LINK_FAILED;
        if (connect(fd, (struct sockaddr *)&addr, len) != 0 || pt_add(link, fd) != 0) {
            close(fd);
            return ZEXT_LINK_FAILED;  // the session dials again on its schedule
        }
        return ZEXT_LINK_OK;
    }
    return ZEXT_LINK_FAILED;  // this program carries streams only
}

static zext_link_result_t pt_send(void *context, zext_link_t link, const uint8_t *data, size_t len,
                                    size_t *written) {
    (void)context;
    struct pt_link *l = pt_find(link);
    if (l == NULL) return ZEXT_LINK_CLOSED;
    for (;;) {
        ssize_t n = send(l->fd, data, len, MSG_DONTWAIT | MSG_NOSIGNAL);
        if (n > 0) {
            *written = (size_t)n;
            return ZEXT_LINK_OK;
        }
        if (n < 0 && errno == EINTR) continue;
        if (n < 0 && (errno == EAGAIN || errno == EWOULDBLOCK)) {
            // The reading thread polls for room and reports the link writable.
            atomic_store(&l->want_write, 1);
            pt_wake(l);
            return ZEXT_LINK_WOULD_BLOCK;
        }
        return ZEXT_LINK_CLOSED;
    }
}

static void pt_close(void *context, zext_link_t link) {
    (void)context;
    if (link == pt.listener && pt.listen_fd >= 0) {
        shutdown(pt.listen_fd, SHUT_RDWR);
        // Taken off the table before it is joined, so pt_threads never reads a thread that has ended.
        pthread_mutex_lock(&pt.lock);
        const int accepting = pt.acceptor_started;
        pt.acceptor_started = 0;
        pthread_mutex_unlock(&pt.lock);
        if (accepting) pthread_join(pt.acceptor, NULL);
        close(pt.listen_fd);
        pt.listen_fd = -1;
        return;
    }
    struct pt_link *l = pt_find(link);
    if (l == NULL) return;
    atomic_store(&l->closing, 1);
    shutdown(l->fd, SHUT_RDWR);
    pt_wake(l);
    pthread_mutex_lock(&l->lock);
    pthread_cond_signal(&l->drained_cond);
    pthread_mutex_unlock(&l->lock);
    pthread_mutex_lock(&pt.lock);
    const int reading = l->reader_started;
    l->reader_started = 0;
    pthread_mutex_unlock(&pt.lock);
    if (reading && !pthread_equal(pthread_self(), l->reader)) pthread_join(l->reader, NULL);
    close(l->fd);
    close(l->wake[0]);
    close(l->wake[1]);
    pthread_mutex_destroy(&l->lock);
    pthread_cond_destroy(&l->drained_cond);
    pthread_mutex_lock(&pt.lock);
    l->used = 0;
    pthread_mutex_unlock(&pt.lock);
}

static void pt_drained(void *context, zext_link_t link) {
    (void)context;
    struct pt_link *l = pt_find(link);
    if (l == NULL) return;
    pthread_mutex_lock(&l->lock);
    l->drained = 1;
    pthread_cond_signal(&l->drained_cond);
    pthread_mutex_unlock(&l->lock);
}

// What one of the transport's own threads holds of the address space, added to `*vsz_kib` and `*commit_kib`: its
// stack's block, the stack and its guard, of which the host charges the stack alone (the guard has no access).
static void pt_stack(pthread_t thread, unsigned long long *vsz_kib, unsigned long long *commit_kib) {
    pthread_attr_t attr;
    if (pthread_getattr_np(thread, &attr) != 0) return;
    void *stack = NULL;
    size_t size = 0, guard = 0;
    if (pthread_attr_getstack(&attr, &stack, &size) == 0 && pthread_attr_getguardsize(&attr, &guard) == 0) {
        *vsz_kib += (unsigned long long)(size + guard) / 1024U;
        *commit_kib += (unsigned long long)size / 1024U;
    }
    pthread_attr_destroy(&attr);
}

// The threads the transport runs now (its acceptor and each link's reader) and their stacks: the harness's
// share of what the listen line reads of the process.
static unsigned pt_threads(unsigned long long *vsz_kib, unsigned long long *commit_kib) {
    unsigned threads = 0;
    pthread_mutex_lock(&pt.lock);
    if (pt.acceptor_started) {
        pt_stack(pt.acceptor, vsz_kib, commit_kib);
        threads++;
    }
    for (unsigned i = 0; i < pt.slots; i++) {
        if (pt.links[i].used && pt.links[i].reader_started) {
            pt_stack(pt.links[i].reader, vsz_kib, commit_kib);
            threads++;
        }
    }
    pthread_mutex_unlock(&pt.lock);
    return threads;
}

static int pt_attach(z_owned_config_t *config, const char *name, unsigned slots) {
    pt.name = name;
    pt.slots = slots;
    zext_transport_t calls;
    memset(&calls, 0, sizeof calls);
    calls.struct_size = sizeof calls;
    calls.open = pt_open;
    calls.send = pt_send;
    calls.close = pt_close;
    calls.drained = pt_drained;
    if (zext_transport_new(&pt.transport, &calls) != Z_OK) return -1;
    return zext_config_set_transport(z_config_loan_mut(config), pt_loan()) == Z_OK ? 0 : -1;
}

#endif

// ---------------------------------------------------------------------------------------------------------
// The options and the session.
// ---------------------------------------------------------------------------------------------------------

struct options {
    const char *role;
    size_t size;
    unsigned pings;
    unsigned warmup_ms;
    unsigned timeout_ms;
    unsigned seconds;
    int batching;
    int drop;
    int match;
    const char *transport_name;
    const char *samples;
    // Puts a second pub offers (-r); 0 for as fast as the session takes them.
    double rate;
    // The links listen waits for before its second line (-k).
    unsigned links;
};

static int usage(void) {
    fprintf(stderr,
            "usage: perf_probe ping|pong|pub|sub|listen|dial -m MODE [-l ENDPOINT] [-e ENDPOINT] [-s SIZE]\n"
            "                  [-n PINGS] [-w WARMUP_MS] [-o TIMEOUT_MS] [-t SECONDS] [-r RATE] [-b] [-d] [-M]\n"
            "                  [-T NAME] [-H FILE] [-k LINKS]\n"
            "       perf_probe limit\n");
    return 2;
}

// Batching on the session around one put (ping, pong) or the whole loop (pub). A build without
// Z_FEATURE_BATCHING has no window to open, and the program refuses -b there before it opens anything.
static void batch_start(const z_loaned_session_t *session) {
#if Z_FEATURE_BATCHING == 1
    zp_batch_start(session);
#else
    (void)session;
#endif
}

static void batch_stop(const z_loaned_session_t *session) {
#if Z_FEATURE_BATCHING == 1
    zp_batch_stop(session);
#else
    (void)session;
#endif
}

static void count_peer(const z_id_t *id, void *context) {
    (void)id;
    (*(int *)context)++;
}

// The peers the session lists now.
static int peer_count(const z_loaned_session_t *session) {
    int peers = 0;
    z_owned_closure_zid_t closure;
    z_closure_zid(&closure, count_peer, NULL, &peers);
    z_info_peers_zid(session, z_closure_zid_move(&closure));
    return peers;
}

// 1 once the session lists a peer, 0 when none came in PEER_WAIT_MS.
static int wait_for_peer(const z_loaned_session_t *session) {
    for (unsigned waited = 0; waited < PEER_WAIT_MS && !terminated; waited += 10) {
        if (peer_count(session) > 0) return 1;
        idle_ms(10);
    }
    return 0;
}

// The publishers a role declares, dropped by main after the session is closed: a callback that answers
// on one (pong) can then never run against a publisher already gone. ping and pub declare two each.
#define MAX_PUBLISHERS 2
static z_owned_publisher_t publishers[MAX_PUBLISHERS];
static int publisher_count = 0;

// A publisher on `key`, held in `publishers`, loaned; NULL when it could not be declared.
static const z_loaned_publisher_t *declare_publisher(const z_loaned_session_t *session, const char *key, int drop) {
    if (publisher_count == MAX_PUBLISHERS) return NULL;
    z_view_keyexpr_t ke;
    if (z_view_keyexpr_from_str(&ke, key) != Z_OK) return NULL;
    z_publisher_options_t opts;
    z_publisher_options_default(&opts);
    opts.congestion_control = drop ? Z_CONGESTION_CONTROL_DROP : Z_CONGESTION_CONTROL_BLOCK;
    z_owned_publisher_t *pub = &publishers[publisher_count];
    if (z_declare_publisher(session, pub, z_view_keyexpr_loan(&ke), &opts) != Z_OK) return NULL;
    publisher_count++;
    return z_publisher_loan(pub);
}

// 1 when `pub` matches a subscriber now, 0 when it does not, -1 when the build cannot say.
static int matched_now(const z_loaned_publisher_t *pub) {
#if Z_FEATURE_MATCHING == 1
    z_matching_status_t status;
    if (z_publisher_get_matching_status(pub, &status) != Z_OK) return -1;
    return status.matching ? 1 : 0;
#else
    (void)pub;
    return -1;
#endif
}

// 1 once `pub` matches a subscriber, 0 when none did in PEER_WAIT_MS. main refuses -M in a build without
// Z_FEATURE_MATCHING, where the publisher can never be seen to match.
static int wait_for_match(const z_loaned_publisher_t *pub) {
    for (unsigned waited = 0; waited < PEER_WAIT_MS && !terminated; waited += 10) {
        if (matched_now(pub) == 1) return 1;
        idle_ms(10);
    }
    return 0;
}

// The client side's publisher on `key`, ready for its first counted put, the same in both arms. As
// upstream's z_pub_thr does ("Timer for sub to prepare"), the server side's declarations are given
// SUB_PREPARE_MS after the open before the publisher is declared; then a peer is waited for, and with -M
// a matching subscriber. A zenoh-pico publisher does not send a put while it knows of no subscriber (its
// write filter), and returns success for it, so a loop started before the declaration arrived counts puts
// that went nowhere. NULL, with the reason printed, when the publisher is not ready.
static const z_loaned_publisher_t *client_publisher(const z_loaned_session_t *session, const struct options *o,
                                                    const char *key) {
    idle_ms(SUB_PREPARE_MS);
    const z_loaned_publisher_t *pub = declare_publisher(session, key, o->drop);
    if (pub == NULL) {
        printf("perf_probe %s: unable to declare the publisher\n", o->role);
        return NULL;
    }
    if (!wait_for_peer(session)) {
        printf("perf_probe %s: no peer in %d ms\n", o->role, PEER_WAIT_MS);
        return NULL;
    }
    if (o->match && !wait_for_match(pub)) {
        printf("perf_probe %s: no subscriber matched the publisher in %d ms\n", o->role, PEER_WAIT_MS);
        return NULL;
    }
    return pub;
}

static int declare_subscriber(const z_loaned_session_t *session, const char *key,
                              void (*callback)(z_loaned_sample_t *, void *), void *context) {
    z_view_keyexpr_t ke;
    if (z_view_keyexpr_from_str(&ke, key) != Z_OK) return -1;
    z_owned_closure_sample_t closure;
    z_closure_sample(&closure, callback, drop_nothing, context);
    return z_declare_background_subscriber(session, z_view_keyexpr_loan(&ke), z_closure_sample_move(&closure),
                                           NULL) == Z_OK
               ? 0
               : -1;
}

static uint64_t sequence_of(const z_loaned_sample_t *sample) {
    uint8_t head[SEQ_BYTES] = {0};
    z_bytes_reader_t reader = z_bytes_get_reader(z_sample_payload(sample));
    z_bytes_reader_read(&reader, head, sizeof head);
    uint64_t seq;
    memcpy(&seq, head, sizeof seq);
    return seq;
}

// ---------------------------------------------------------------------------------------------------------
// pong
// ---------------------------------------------------------------------------------------------------------

static struct {
    const z_loaned_session_t *session;
    const z_loaned_publisher_t *pub;
    int batching;
    _Atomic uint64_t answered;
    // Whether the first ping's CPU was read, apart from what it read: on Windows the CPU of a process
    // moves on at the host's clock tick only, so a process that used less than one tick before its first
    // ping reads 0, a reading and not an absence.
    _Atomic int first_claimed;
    _Atomic int first_taken;
    _Atomic uint64_t first_cpu_ns;
    _Atomic uint64_t stop_cpu_ns;
    // The heap blocks obtained at the first ping and at the stop, read beside the CPU (`heap_blocks`).
    _Atomic uint64_t first_blocks;
    _Atomic uint64_t stop_blocks;
    _Atomic int stopped;
} pong_state;

static void on_ping(z_loaned_sample_t *sample, void *context) {
    (void)context;
    // One callback claims the reading; the flag the main thread reads is set after the value it guards.
    if (!atomic_exchange(&pong_state.first_claimed, 1)) {
        atomic_store(&pong_state.first_cpu_ns, cpu_ns());
        atomic_store(&pong_state.first_blocks, heap_blocks());
        atomic_store(&pong_state.first_taken, 1);
    }
    z_owned_bytes_t payload;
    z_bytes_clone(&payload, z_sample_payload(sample));
    if (pong_state.batching) batch_start(pong_state.session);
    z_publisher_put(pong_state.pub, z_bytes_move(&payload), NULL);
    if (pong_state.batching) batch_stop(pong_state.session);
    atomic_fetch_add_explicit(&pong_state.answered, 1, memory_order_relaxed);
}

static void on_stop(z_loaned_sample_t *sample, void *context) {
    (void)sample;
    (void)context;
    // The time first and the flag after it: the main thread reads the time once it sees the flag.
    uint64_t expected = 0;
    if (atomic_compare_exchange_strong(&pong_state.stop_cpu_ns, &expected, cpu_ns())) {
        atomic_store(&pong_state.stop_blocks, heap_blocks());
        atomic_store(&pong_state.stopped, 1);
    }
}

static int run_pong(const z_loaned_session_t *session, const struct options *o) {
    pong_state.session = session;
    pong_state.pub = declare_publisher(session, KEY_PONG, o->drop);
    pong_state.batching = o->batching;
    if (pong_state.pub == NULL) {
        printf("perf_probe pong: unable to declare the publisher\n");
        return 1;
    }
    if (declare_subscriber(session, KEY_PING, on_ping, NULL) != 0 ||
        declare_subscriber(session, KEY_STOP, on_stop, NULL) != 0) {
        printf("perf_probe pong: unable to declare the subscribers\n");
        return 1;
    }
    while (!terminated && !atomic_load(&pong_state.stopped)) idle_ms(5);
    int by_stop = atomic_load(&pong_state.stopped);
    uint64_t end = by_stop ? atomic_load(&pong_state.stop_cpu_ns) : cpu_ns();
    int taken = atomic_load(&pong_state.first_taken);
    uint64_t start = atomic_load(&pong_state.first_cpu_ns);
    printf("perf_probe pong answered=%llu cpu_ns=%llu stopped_by=%s\n",
           (unsigned long long)atomic_load(&pong_state.answered),
           (unsigned long long)(taken && end > start ? end - start : 0), by_stop ? "stop" : "signal");
    fflush(stdout);
    if (by_stop && taken) {
        print_heap(atomic_load(&pong_state.first_blocks), atomic_load(&pong_state.stop_blocks),
                   atomic_load(&pong_state.answered));
    }
    return 0;
}

// ---------------------------------------------------------------------------------------------------------
// ping
// ---------------------------------------------------------------------------------------------------------

static _Atomic uint64_t last_answer;

static void on_pong(z_loaned_sample_t *sample, void *context) {
    (void)context;
    atomic_store_explicit(&last_answer, sequence_of(sample), memory_order_release);
}

static int compare_u64(const void *a, const void *b) {
    const uint64_t x = *(const uint64_t *)a, y = *(const uint64_t *)b;
    return (x > y) - (x < y);
}

// The nearest-rank percentile of `n` sorted values: the smallest value with at least p percent at or below it.
static uint64_t nearest_rank(const uint64_t *sorted, size_t n, unsigned p) {
    size_t rank = (size_t)(((uint64_t)p * n + 99U) / 100U);
    if (rank < 1) rank = 1;
    return sorted[rank - 1];
}

// -H FILE: each counted round trip in the order it was made, a line `<start_ns> <rtt_ns>` with its start from
// the first one's, so a tail is read as a histogram and in time (a period, a burst) and not only as a rank.
// A file that cannot be written is said on stderr and leaves the figures as they are.
static void write_samples(const char *path, const uint64_t *at, const uint64_t *rtt, size_t counted) {
    FILE *out = fopen(path, "w");
    if (out == NULL) {
        fprintf(stderr, "perf_probe ping: unable to write the samples to %s\n", path);
        return;
    }
    for (size_t i = 0; i < counted; i++) {
        fprintf(out, "%llu %llu\n", (unsigned long long)at[i], (unsigned long long)rtt[i]);
    }
    fclose(out);
}

// One round trip of `seq`: its time in nanoseconds, or 0 when no answer came in `timeout_ns`.
static uint64_t round_trip(const z_loaned_session_t *session, const z_loaned_publisher_t *pub, uint8_t *buf,
                           const struct options *o, uint64_t seq, uint64_t timeout_ns) {
    memcpy(buf, &seq, sizeof seq);
    z_owned_bytes_t payload;
    if (z_bytes_copy_from_buf(&payload, buf, o->size) != Z_OK) return 0;
    const uint64_t t0 = now_ns();
    if (o->batching) batch_start(session);
    z_result_t rc = z_publisher_put(pub, z_bytes_move(&payload), NULL);
    if (o->batching) batch_stop(session);
    if (rc != Z_OK) return 0;
    for (unsigned spin = 0;; spin++) {
        if (atomic_load_explicit(&last_answer, memory_order_acquire) == seq) return now_ns() - t0;
        // A step may wait for input, so a stepped session's clock is read after every step.
        if ((PROGRAM_STEPS || (spin & 255U) == 0) && now_ns() - t0 > timeout_ns) return 0;
        step_session();
    }
}

static int run_ping(const z_loaned_session_t *session, const struct options *o) {
    // The answers' subscriber first, so its declaration is on its way while the publisher is prepared.
    if (declare_subscriber(session, KEY_PONG, on_pong, NULL) != 0) {
        printf("perf_probe ping: unable to declare the subscriber\n");
        return 1;
    }
    const z_loaned_publisher_t *pub = client_publisher(session, o, KEY_PING);
    if (pub == NULL) return 1;
    const z_loaned_publisher_t *stop = declare_publisher(session, KEY_STOP, 0);
    if (stop == NULL) {
        printf("perf_probe ping: unable to declare the stop publisher\n");
        return 1;
    }
    uint8_t *buf = malloc(o->size);
    uint64_t *rtt = malloc(sizeof *rtt * (o->pings > 0 ? o->pings : 1));
    // With -H, the start of each counted round trip (from the first) beside its time, for the file.
    uint64_t *at = o->samples != NULL ? malloc(sizeof *at * (o->pings > 0 ? o->pings : 1)) : NULL;
    if (buf == NULL || rtt == NULL || (o->samples != NULL && at == NULL)) {
        printf("perf_probe ping: out of memory\n");
        return 1;
    }
    memset(buf, 1, o->size);
    const uint64_t timeout_ns = (uint64_t)o->timeout_ms * 1000000ULL;
    uint64_t seq = 0, all = 0;
    const uint64_t cpu0 = cpu_ns(), blocks0 = heap_blocks();
    const uint64_t warm_end = now_ns() + (uint64_t)o->warmup_ms * 1000000ULL;
    while (now_ns() < warm_end && !terminated) {
        if (round_trip(session, pub, buf, o, ++seq, timeout_ns) > 0) all++;
    }
    size_t counted = 0;
    unsigned lost = 0;
    int aborted = 0;
    const uint64_t first_ns = now_ns();
    for (unsigned i = 0; i < o->pings && !terminated; i++) {
        const uint64_t start_ns = now_ns();
        uint64_t t = round_trip(session, pub, buf, o, ++seq, timeout_ns);
        if (t > 0) {
            if (at != NULL) at[counted] = start_ns - first_ns;
            rtt[counted++] = t;
            all++;
        } else if (++lost > o->pings / 10U) {
            aborted = 1;
            break;
        }
    }
    const uint64_t cpu1 = cpu_ns(), blocks1 = heap_blocks();
    if (at != NULL) write_samples(o->samples, at, rtt, counted);
    uint64_t p50 = 0, p90 = 0, p99 = 0, lo = 0, hi = 0, mean = 0;
    if (counted > 0) {
        qsort(rtt, counted, sizeof *rtt, compare_u64);
        uint64_t sum = 0;
        for (size_t i = 0; i < counted; i++) sum += rtt[i];
        p50 = nearest_rank(rtt, counted, 50);
        p90 = nearest_rank(rtt, counted, 90);
        p99 = nearest_rank(rtt, counted, 99);
        lo = rtt[0];
        hi = rtt[counted - 1];
        mean = sum / counted;
    }
    printf("perf_probe ping round_trips=%zu lost=%u aborted=%d p50_ns=%llu p90_ns=%llu p99_ns=%llu min_ns=%llu "
           "max_ns=%llu mean_ns=%llu all_round_trips=%llu cpu_ns=%llu\n",
           counted, lost, aborted, (unsigned long long)p50, (unsigned long long)p90, (unsigned long long)p99,
           (unsigned long long)lo, (unsigned long long)hi, (unsigned long long)mean, (unsigned long long)all,
           (unsigned long long)(cpu1 - cpu0));
    fflush(stdout);
    print_heap(blocks0, blocks1, all);
    // Three stops, apart: a datagram transport may lose one.
    for (int i = 0; i < 3; i++) {
        z_owned_bytes_t payload;
        z_bytes_copy_from_buf(&payload, buf, SEQ_BYTES);
        trace("stop put begin");
        z_result_t put = z_publisher_put(stop, z_bytes_move(&payload), NULL);
        trace_rc("stop put end", (int)put);
        idle_ms(20);
    }
    free(at);
    free(rtt);
    free(buf);
    return 0;
}

// ---------------------------------------------------------------------------------------------------------
// sub
// ---------------------------------------------------------------------------------------------------------

static _Atomic uint64_t received_count;
static _Atomic uint64_t received_bytes;

static void on_thr(z_loaned_sample_t *sample, void *context) {
    (void)context;
    atomic_fetch_add_explicit(&received_bytes, z_bytes_len(z_sample_payload(sample)), memory_order_relaxed);
    atomic_fetch_add_explicit(&received_count, 1, memory_order_relaxed);
}

// The first end marker: the publisher's count it carries and the samples handed to this subscriber before it,
// read in the callback that hands the marker on, which runs after those of the samples before it. The main
// thread reads them once `end_seen` is set.
static _Atomic int end_claimed;
static _Atomic int end_seen;
static uint64_t end_pub_sent;
static uint64_t end_received;

static void on_end(z_loaned_sample_t *sample, void *context) {
    (void)context;
    int expected = 0;
    if (!atomic_compare_exchange_strong(&end_claimed, &expected, 1)) return;
    end_received = atomic_load(&received_count);
    end_pub_sent = sequence_of(sample);
    atomic_store_explicit(&end_seen, 1, memory_order_release);
}

// The end marker's line, printed once, when the first marker has arrived: looked for at every look of
// watch_for, so a subscriber whose window outlasts the publisher (one a run stops with a signal) says it too.
static int end_reported;

static void report_end(void) {
    if (end_reported || !atomic_load_explicit(&end_seen, memory_order_acquire)) return;
    end_reported = 1;
    printf("perf_probe sub end pub_sent=%llu received_before_end=%llu\n", (unsigned long long)end_pub_sent,
           (unsigned long long)end_received);
    fflush(stdout);
}

// The count the main thread last saw and when it last saw it grow: a delivery that stops is told from
// one that never started, at the cost of a look every 10 ms and none per sample.
static uint64_t watched_count;
static uint64_t last_growth_ns;

static void watch_for(unsigned ms) {
    const uint64_t until = now_ns() + (uint64_t)ms * 1000000ULL;
    while (!terminated) {
        const uint64_t n = atomic_load_explicit(&received_count, memory_order_relaxed);
        if (n != watched_count) {
            watched_count = n;
            last_growth_ns = now_ns();
        }
        report_end();
        const uint64_t now = now_ns();
        if (now >= until) return;
        idle_ms(until - now < 10000000ULL ? (unsigned)((until - now + 999999ULL) / 1000000ULL) : 10U);
    }
}

static int run_sub(const z_loaned_session_t *session, const struct options *o) {
    // The marker's subscriber first, so its declaration reaches the publisher before the one it waits on.
    if (declare_subscriber(session, KEY_END, on_end, NULL) != 0 ||
        declare_subscriber(session, KEY_THR, on_thr, NULL) != 0) {
        printf("perf_probe sub: unable to declare the subscribers\n");
        return 1;
    }
    // The first sample starts the clock; a publisher that never came leaves no window to print.
    while (!terminated && atomic_load_explicit(&received_count, memory_order_relaxed) == 0) idle_ms(1);
    const uint64_t first_ns = now_ns();
    if (!terminated) watch_for(o->warmup_ms);
    if (!terminated) {
        const uint64_t n0 = atomic_load(&received_count), b0 = atomic_load(&received_bytes);
        const uint64_t t0 = now_ns(), c0 = cpu_ns(), blocks0 = heap_blocks();
        watch_for(o->seconds * 1000U);
        const uint64_t n1 = atomic_load(&received_count), b1 = atomic_load(&received_bytes);
        const uint64_t t1 = now_ns(), c1 = cpu_ns(), blocks1 = heap_blocks();
        if (!terminated) {
            printf("perf_probe sub received=%llu bytes=%llu window_ns=%llu cpu_ns=%llu start_ns=%llu end_ns=%llu "
                   "first_ns=%llu\n",
                   (unsigned long long)(n1 - n0), (unsigned long long)(b1 - b0), (unsigned long long)(t1 - t0),
                   (unsigned long long)(c1 - c0), (unsigned long long)t0, (unsigned long long)t1,
                   (unsigned long long)first_ns);
            fflush(stdout);
            print_heap(blocks0, blocks1, n1 - n0);
        }
    }
    while (!terminated) watch_for(10);
    report_end();
    printf("perf_probe sub total=%llu last_growth_ns=%llu peers=%d\n",
           (unsigned long long)atomic_load(&received_count), (unsigned long long)last_growth_ns,
           peer_count(session));
    fflush(stdout);
    return 0;
}

// ---------------------------------------------------------------------------------------------------------
// listen and dial
// ---------------------------------------------------------------------------------------------------------

// What the process reserves of the host as listen's session holds `links` links (the header's listen line). 0,
// or -1 when the host gave no figure.
static int print_reserved(unsigned links) {
    struct reserved now;
    memset(&now, 0, sizeof now);
    unsigned long long harness_vsz_kib = 0, harness_commit_kib = 0;
    unsigned harness_threads = 0;
#ifdef PERF_PROGRAM_TRANSPORT
    harness_threads = pt_threads(&harness_vsz_kib, &harness_commit_kib);
#endif
    if (reserved_now(&now) != 0) {
        printf("perf_probe listen: the host gave no figure of what the process reserves\n");
        return -1;
    }
    printf("perf_probe listen links=%u vsz_kib=%llu commit_kib=%llu rss_kib=%llu harness_threads=%u "
           "harness_vsz_kib=%llu harness_commit_kib=%llu",
           links, now.vsz_kib, now.commit_kib, now.rss_kib, harness_threads, harness_vsz_kib, harness_commit_kib);
    if (now.threads >= 0) printf(" threads=%d", now.threads);
    printf("\n");
    fflush(stdout);
    return 0;
}

static int run_listen(const z_loaned_session_t *session, const struct options *o) {
    if (print_reserved(0) != 0) return 1;
    const uint64_t until = now_ns() + ((uint64_t)PEER_WAIT_MS + (uint64_t)LINK_WAIT_MS * o->links) * 1000000ULL;
    int listed = peer_count(session);
    while (!terminated && listed < (int)o->links && now_ns() < until) {
        idle_ms(10);
        listed = peer_count(session);
    }
    if (listed >= (int)o->links) {
        if (print_reserved(o->links) != 0) return 1;
    } else if (!terminated) {
        printf("perf_probe listen reached=%d of=%u\n", listed, o->links);
        fflush(stdout);
    }
    while (!terminated) idle_ms(10);
    return 0;
}

static int run_dial(const z_loaned_session_t *session, const struct options *o) {
    (void)o;
    printf("perf_probe dial peers=%d\n", wait_for_peer(session) ? peer_count(session) : 0);
    fflush(stdout);
    while (!terminated) idle_ms(10);
    return 0;
}

// ---------------------------------------------------------------------------------------------------------
// pub
// ---------------------------------------------------------------------------------------------------------

// Put the end marker on `marker` END_MARKS times, END_GAP_MS apart, each carrying `sent`; the number of the
// marker's puts that returned 0.
static int put_end_marks(const z_loaned_publisher_t *marker, unsigned long long sent) {
    int put = 0;
    uint8_t mark[SEQ_BYTES];
    const uint64_t count = (uint64_t)sent;
    memcpy(mark, &count, sizeof count);
    for (int i = 0; i < END_MARKS && !terminated; i++) {
        z_owned_bytes_t payload;
        if (z_bytes_copy_from_buf(&payload, mark, sizeof mark) == Z_OK &&
            z_publisher_put(marker, z_bytes_move(&payload), NULL) == Z_OK) {
            put++;
        }
        idle_ms(END_GAP_MS);
    }
    return put;
}

static int run_pub(const z_loaned_session_t *session, const struct options *o) {
    const z_loaned_publisher_t *loaned = client_publisher(session, o, KEY_THR);
    if (loaned == NULL) return 1;
    // The marker's publisher blocks as the counted one does, so a full link holds it back rather than drops it.
    const z_loaned_publisher_t *marker = declare_publisher(session, KEY_END, 0);
    if (marker == NULL) {
        printf("perf_probe pub: unable to declare the end marker's publisher\n");
        return 1;
    }
    if (o->match && !wait_for_match(marker)) {
        printf("perf_probe pub: no subscriber matched the end marker's publisher in %d ms\n", PEER_WAIT_MS);
        return 1;
    }
    uint8_t *buf = malloc(o->size);
    if (buf == NULL) {
        printf("perf_probe pub: out of memory\n");
        return 1;
    }
    memset(buf, 1, o->size);
    z_owned_bytes_t payload;
    if (z_bytes_copy_from_buf(&payload, buf, o->size) != Z_OK) {
        printf("perf_probe pub: unable to make the payload\n");
        return 1;
    }
    unsigned long long sent = 0, failed = 0, late = 0;
    const uint64_t t0 = now_ns(), c0 = cpu_ns(), end = t0 + (uint64_t)o->seconds * 1000000000ULL;
    const uint64_t blocks0 = heap_blocks();
    uint64_t t1 = t0;
    // With batching, one window per cycle of BATCH_CYCLE_NS, closed (and so flushed) at the cycle's end
    // and opened again: the puts of a cycle are one batch, and a full batch leaves inside it.
    uint64_t cycle_end = t0 + BATCH_CYCLE_NS;
    unsigned long long cycles = 0;
    // With -M, when the publisher was first seen to match no subscriber any more, looked at every 100 ms: a
    // put then returns success and goes nowhere, so the reader can tell a sender that lost its peer from a
    // receiver that stopped reading. Without -M (a group, which carries no declarations) there is no
    // match to lose, and the line says 0 and -1.
    uint64_t next_look = t0, lost_match_ns = 0;
    uint64_t next_step = t0;
    const int paced = o->rate > 0.0;
    if (paced) {
        // The slots of the offered rate are the batch cycles: a slot's puts are its one window.
        const double per_slot = o->rate * (double)BATCH_CYCLE_NS / 1e9;
        double owed = 0.0;
        for (uint64_t slot = 0; !terminated; slot++) {
            const uint64_t target = t0 + slot * BATCH_CYCLE_NS;
            if (target >= end) break;
            pub_step(&next_step);
            pace_until(target);
            t1 = now_ns();
            if (t1 - target >= BATCH_CYCLE_NS) late++;
            if (o->match && t1 >= next_look) {
                next_look = t1 + 100000000ULL;
                if (lost_match_ns == 0 && matched_now(loaned) == 0) lost_match_ns = t1;
            }
            owed += per_slot;
            const unsigned long long n = (unsigned long long)owed;
            owed -= (double)n;
            if (n == 0) continue;
            if (o->batching) {
                batch_start(session);
                cycles++;
            }
            for (unsigned long long i = 0; i < n && !terminated; i++) {
                z_owned_bytes_t p;
                z_bytes_clone(&p, z_bytes_loan(&payload));
                if (z_publisher_put(loaned, z_bytes_move(&p), NULL) == Z_OK) {
                    sent++;
                } else {
                    failed++;
                }
            }
            if (o->batching) batch_stop(session);
        }
    }
    if (o->batching && !paced) batch_start(session);
    for (unsigned i = 0; !paced && !terminated; i++) {
        if ((i & 63U) == 0) {
            if ((t1 = now_ns()) >= end) break;
            pub_step(&next_step);
            if (o->match && t1 >= next_look) {
                next_look = t1 + 100000000ULL;
                if (lost_match_ns == 0 && matched_now(loaned) == 0) lost_match_ns = t1;
            }
            if (o->batching && t1 >= cycle_end) {
                batch_stop(session);
                batch_start(session);
                cycles++;
                cycle_end = t1 + BATCH_CYCLE_NS;
            }
        }
        z_owned_bytes_t p;
        z_bytes_clone(&p, z_bytes_loan(&payload));
        if (z_publisher_put(loaned, z_bytes_move(&p), NULL) == Z_OK) {
            sent++;
        } else {
            failed++;
        }
    }
    if (o->batching && !paced) batch_stop(session);
    const uint64_t c1 = cpu_ns(), blocks1 = heap_blocks();
    t1 = now_ns();
    // The windows opened: a paced slot opens one when it puts, the unpaced loop one at its start and one a cycle.
    const unsigned long long windows = !o->batching ? 0ULL : paced ? cycles : cycles + 1;
    const int marks = put_end_marks(marker, sent);
    printf("perf_probe pub sent=%llu failed=%llu elapsed_ns=%llu cpu_ns=%llu start_ns=%llu end_ns=%llu "
           "batch_cycles=%llu lost_match_ns=%llu matched_at_end=%d peers_at_end=%d end_marks=%d rate=%.1f "
           "late_slots=%llu\n",
           sent, failed, (unsigned long long)(t1 - t0), (unsigned long long)(c1 - c0), (unsigned long long)t0,
           (unsigned long long)t1, windows, (unsigned long long)lost_match_ns,
           o->match ? matched_now(loaned) : -1, peer_count(session), marks, o->rate, late);
    fflush(stdout);
    print_heap(blocks0, blocks1, sent);
    z_bytes_drop(z_bytes_move(&payload));
    free(buf);
    // The session is kept until the runner stops it, once the subscriber said what reached it: a close now
    // could drop what the library still holds for a reader that is behind.
    while (!terminated) idle_ms(10);
    return 0;
}

// ---------------------------------------------------------------------------------------------------------

int main(int argc, char **argv) {
#ifdef _WIN32
    // Unbuffered: MSVC's C library has no line buffering, and Linux's runner line-buffers each program
    // (stdbuf -oL), so what a process printed is in its file even when it is stopped hard.
    setvbuf(stdout, NULL, _IONBF, 0);
#endif
    if (argc < 2) return usage();
    struct options o = {argv[1], 8, 20000, 3000, 100, 5, 0, 0, 0, NULL, NULL, 0.0, 0};
    z_owned_config_t config;
    z_config_default(&config);
    int opt;
    // The role is the first word; the options follow it, read as a command line of their own.
    while ((opt = getopt(argc - 1, argv + 1, "m:l:e:s:n:w:o:t:r:bdMT:H:k:")) != -1) {
        switch (opt) {
            case 'm':
                zp_config_insert(z_config_loan_mut(&config), Z_CONFIG_MODE_KEY, optarg);
                break;
            case 'l':
                zp_config_insert(z_config_loan_mut(&config), Z_CONFIG_LISTEN_KEY, optarg);
                break;
            case 'e':
                zp_config_insert(z_config_loan_mut(&config), Z_CONFIG_CONNECT_KEY, optarg);
                break;
            case 's':
                o.size = (size_t)strtoul(optarg, NULL, 10);
                break;
            case 'n':
                o.pings = (unsigned)strtoul(optarg, NULL, 10);
                break;
            case 'w':
                o.warmup_ms = (unsigned)strtoul(optarg, NULL, 10);
                break;
            case 'o':
                o.timeout_ms = (unsigned)strtoul(optarg, NULL, 10);
                break;
            case 't':
                o.seconds = (unsigned)strtoul(optarg, NULL, 10);
                break;
            case 'r':
                o.rate = strtod(optarg, NULL);
                break;
            case 'b':
                o.batching = 1;
                break;
            case 'd':
                o.drop = 1;
                break;
            case 'M':
                o.match = 1;
                break;
            case 'T':
                o.transport_name = optarg;
                break;
            case 'H':
                o.samples = optarg;
                break;
            case 'k':
                o.links = (unsigned)strtoul(optarg, NULL, 10);
                break;
            default:
                return usage();
        }
    }
    const int ping = strcmp(o.role, "ping") == 0, pong = strcmp(o.role, "pong") == 0;
    const int pub = strcmp(o.role, "pub") == 0, sub = strcmp(o.role, "sub") == 0;
    const int listen_role = strcmp(o.role, "listen") == 0, dial = strcmp(o.role, "dial") == 0;
    if (strcmp(o.role, "limit") == 0) {
        z_config_drop(z_config_move(&config));
        printf("perf_probe limit links=%llu\n", PERF_LISTEN_LIMIT);
        return 0;
    }
    if (!ping && !pong && !pub && !sub && !listen_role && !dial) return usage();
    if (listen_role && o.links == 0) {
        fprintf(stderr, "perf_probe: listen waits for -k LINKS links, at least one\n");
        return 2;
    }
    trace_role = o.role;
    atexit(trace_exit);
    if (o.rate < 0.0 || (o.rate > 0.0 && !pub)) {
        fprintf(stderr, "perf_probe: -r is a rate of puts a second, which pub alone offers\n");
        return 2;
    }
    if (o.rate > 0.0 && pace_init() != 0) {
        fprintf(stderr, "perf_probe: this host has no high-resolution timer to pace -r by\n");
        return 2;
    }
    if ((ping || pub) && o.size < SEQ_BYTES) {
        fprintf(stderr, "perf_probe: a payload is at least %d bytes (the sequence number)\n", SEQ_BYTES);
        return 2;
    }
#if Z_FEATURE_BATCHING != 1
    if (o.batching) {
        fprintf(stderr, "perf_probe: this library is built without Z_FEATURE_BATCHING, so -b has no window\n");
        return 2;
    }
#endif
#if Z_FEATURE_MATCHING != 1
    if (o.match) {
        fprintf(stderr, "perf_probe: this library is built without Z_FEATURE_MATCHING, so -M cannot be asked\n");
        return 2;
    }
#endif
#ifdef PERF_WZ_ARM
    if (zp_config_insert(z_config_loan_mut(&config), ZEXT_CONFIG_LIMITS_KEY, PERF_SESSION_LIMITS) != Z_OK) {
        printf("perf_probe %s: unable to state the session's limits (%s)\n", o.role, PERF_SESSION_LIMITS);
        return 1;
    }
#endif
    if (o.transport_name != NULL) {
#ifdef PERF_PROGRAM_TRANSPORT
        if (pt_attach(&config, o.transport_name, listen_role ? PT_MAX_LINKS : PT_ROLE_LINKS) != 0) {
            printf("perf_probe %s: unable to attach the program's transport\n", o.role);
            return 1;
        }
#else
        fprintf(stderr, "perf_probe: -T needs a build with PERF_PROGRAM_TRANSPORT (wz only)\n");
        return 2;
#endif
    }

#ifdef _WIN32
    if (watch_for_stop() != 0) {
        printf("perf_probe %s: unable to watch for the stop event\n", o.role);
        return 1;
    }
#else
    struct sigaction action;
    memset(&action, 0, sizeof action);
    action.sa_handler = on_terminate;
    sigaction(SIGTERM, &action, NULL);
    sigaction(SIGINT, &action, NULL);
#endif

#ifndef _WIN32
    print_map("start");
    print_plan(z_config_loan(&config));
#endif
    z_owned_session_t session;
    z_result_t opened = z_open(&session, z_config_move(&config), NULL);
    if (opened != Z_OK) {
        printf("perf_probe %s: unable to open the session (%d)\n", o.role, (int)opened);
        return 1;
    }
    const z_loaned_session_t *loaned = z_session_loan(&session);
#if PROGRAM_STEPS
    stepped_session = loaned;
#endif
#ifndef _WIN32
    print_map("open");
    print_parts(loaned);
#endif
    heap_watch();
    int rc = ping          ? run_ping(loaned, &o)
             : pong        ? run_pong(loaned, &o)
             : pub         ? run_pub(loaned, &o)
             : sub         ? run_sub(loaned, &o)
             : listen_role ? run_listen(loaned, &o)
                           : run_dial(loaned, &o);
    trace("role done");
    heap_mark();
#ifndef _WIN32
    print_smaps();
    print_map("ran");
#endif
    // Closed first, so no callback runs while its publisher is dropped.
#if PROGRAM_STEPS
    stepped_session = NULL;
#endif
    trace("z_close begin");
    z_result_t closed = z_close(z_session_loan_mut(&session), NULL);
    trace_rc("z_close end", (int)closed);
    for (int i = 0; i < publisher_count; i++) {
        trace("z_publisher_drop begin");
        z_publisher_drop(z_publisher_move(&publishers[i]));
        trace("z_publisher_drop end");
    }
    trace("z_session_drop begin");
    z_session_drop(z_session_move(&session));
    trace("z_session_drop end");
#ifdef PERF_PROGRAM_TRANSPORT
    if (o.transport_name != NULL) zext_transport_drop(zext_transport_move(&pt.transport));
#endif
    print_usage();
    return rc;
}

#else
int main(void) {
    printf("perf_probe: this zenoh-pico is built without publication or subscription\n");
    return 2;
}
#endif
