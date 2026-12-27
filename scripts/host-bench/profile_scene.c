// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
// One scene a release of the C library is recorded from (deploy/profiles/scenes.toml, docs/design/release-profile.md
// section 4), run against an instrumented build of it by scripts/lib/profile_scenes.py:
//
//   profile_scene OPERATION TRANSPORT SIZE PEERS COUNT
//
// OPERATION is one of
//   put         each of PEERS sessions publishes COUNT samples of SIZE bytes to the hub;
//   put-window  the same in batch windows of WINDOW puts;
//   put-worded  the same by z_put, each with an encoding and an attachment;
//   fan-out     the hub publishes COUNT samples of SIZE bytes to every peer;
//   echo        a peer publishes, and the hub's callback publishes the same bytes back before the next one;
//   get         the peers in turn ask the hub's queryable, which replies SIZE bytes, and wait for the final;
//   declare     the peers in turn declare a subscriber, a publisher and a queryable, and undeclare them;
//   token       the peers in turn declare a liveliness token and undeclare it, and the hub's subscriber hears both;
//   open        the peers in turn open a session to the hub and close it.
// TRANSPORT is tcp, the hub listening on the loopback, or multicast, every session a member of one group there.
//
// Two processes, the hub and the peers, since a library of one thread answers an open only while its own program
// steps it: the program starts itself again as the hub (the argument HUB_WORD, and the descriptor of the memory both
// count in), so each process writes the counts of its own run as it exits. It measures nothing. What it says is
// whether the scene ran: over TCP every sample, reply and final came; over a group, which promises none, some did.
// Exit 0 says so, and 1 with the reason on standard output that it did not.
#define _GNU_SOURCE
#include <arpa/inet.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

#include "bench_api.h"
#include "bench_window.h"

#define PEERS_MOST 8
#define SIZE_MOST 65536
// The puts of one batch window, and how many samples may be on their way before a publisher waits for them.
#define WINDOW 8UL
#define AHEAD 16UL
// The bound of every wait. A group's stops sooner, once it heard nothing new for QUIET_NS.
#define BOUND_NS 60000000000ULL
#define QUIET_NS 20000000ULL
#define HUB_WORD "hub"
#define KEY_DATA "scene/data"
#define KEY_BACK "scene/back"
#define KEY_ASK "scene/ask"
#define KEY_TOKEN "scene/token"

// What the two processes tell each other.
struct shared {
    // The port the hub is at, chosen before the hub's process starts.
    int port;
    _Atomic int ready;
    _Atomic int peers_ready;
    _Atomic int ended;
    _Atomic int failed;
    // The samples each peer of a fan-out took; those the hub took are its first.
    _Atomic unsigned long taken[PEERS_MOST];
    _Atomic unsigned long back;
    _Atomic unsigned long tokens;
};

static struct shared *shared;
static const char *operation;
static int on_group;
static size_t size;
static unsigned peers;
static unsigned long count;
static char endpoint[96];
static uint8_t *data;
static z_owned_session_t sessions[PEERS_MOST];
static unsigned opened;
static _Atomic unsigned long replies;
static _Atomic unsigned long finals;

static int is(const char *name) { return strcmp(operation, name) == 0; }

static int fail(const char *what, int code) {
    printf("profile_scene: %s: %s (%d)\n", operation, what, code);
    fflush(stdout);
    atomic_store(&shared->failed, 1);
    return 1;
}

// A turn of a wait: a library of one thread reads its links only as it is stepped.
static void turn(void) {
#if Z_FEATURE_MULTI_THREAD == 1
    const struct timespec look = {0, 200000L};
    nanosleep(&look, NULL);
#else
    for (unsigned i = 0; i < opened; i++) (void)zp_spin_once(z_loan(sessions[i]));
#endif
}

// The least of the `width` counters at `counters`.
static unsigned long least(_Atomic unsigned long *counters, unsigned width) {
    unsigned long found = atomic_load(&counters[0]);
    for (unsigned i = 1; i < width; i++) {
        const unsigned long one = atomic_load(&counters[i]);
        if (one < found) found = one;
    }
    return found;
}

// Waits until each of the `width` counters at `counters` is at least `target`: 1 once they are, 0 where the bound ran
// out or the other process failed. With `quiet`, 0 too once the least of them stood still for QUIET_NS.
static int reaches(_Atomic unsigned long *counters, unsigned width, unsigned long target, int quiet) {
    const uint64_t begin = bench_now_ns();
    uint64_t grown = begin;
    unsigned long last = least(counters, width);
    for (;;) {
        const unsigned long now = least(counters, width);
        if (now >= target) return 1;
        const uint64_t at = bench_now_ns();
        if (now != last) {
            last = now;
            grown = at;
        }
        if (at - begin > BOUND_NS || atomic_load(&shared->failed) || (quiet && at - grown > QUIET_NS)) return 0;
        turn();
    }
}

static int raised(_Atomic int *flag) {
    const uint64_t begin = bench_now_ns();
    while (!atomic_load(flag)) {
        if (bench_now_ns() - begin > BOUND_NS || atomic_load(&shared->failed)) return 0;
        turn();
    }
    return 1;
}

static int open_session(z_owned_session_t *session, int hub) {
    z_owned_config_t config;
    z_config_default(&config);
    const uint8_t key = hub || on_group ? Z_CONFIG_LISTEN_KEY : Z_CONFIG_CONNECT_KEY;
    if (BENCH_CONFIG_INSERT(config, Z_CONFIG_MODE_KEY, "peer") < 0 || BENCH_CONFIG_INSERT(config, key, endpoint) < 0) {
        z_drop(z_move(config));
        return -1;
    }
    return z_open(session, z_move(config), NULL);
}

static void on_data(z_loaned_sample_t *sample, void *context) {
    (void)sample;
    atomic_fetch_add((_Atomic unsigned long *)context, 1);
}

static z_result_t put_plain(const z_loaned_session_t *session, const char *name, int worded) {
    z_view_keyexpr_t key;
    z_view_keyexpr_from_str(&key, name);
    z_owned_bytes_t payload;
    z_bytes_copy_from_buf(&payload, data, size);
    z_put_options_t options;
    z_put_options_default(&options);
    options.congestion_control = Z_CONGESTION_CONTROL_BLOCK;
    z_owned_encoding_t encoding;
    z_owned_bytes_t attachment;
    if (worded) {
        z_encoding_from_str(&encoding, "text/plain;utf-8");
        z_bytes_copy_from_buf(&attachment, data, 12);
        options.encoding = z_move(encoding);
        options.attachment = z_move(attachment);
    }
    return z_put(session, z_loan(key), z_move(payload), &options);
}

static void on_echo(z_loaned_sample_t *sample, void *context) {
    (void)sample;
    (void)context;
    if (put_plain(z_loan(sessions[0]), KEY_BACK, 0) < 0) atomic_store(&shared->failed, 1);
}

static void on_query(z_loaned_query_t *query, void *context) {
    (void)context;
    z_owned_bytes_t reply;
    z_bytes_copy_from_buf(&reply, data, size);
    (void)z_query_reply(query, z_query_keyexpr(query), z_move(reply), NULL);
}

static void on_query_ignored(z_loaned_query_t *query, void *context) {
    (void)query;
    (void)context;
}

static void on_reply(z_loaned_reply_t *reply, void *context) {
    (void)context;
    if (z_reply_is_ok(reply)) atomic_fetch_add(&replies, 1);
}

static void on_final(void *context) {
    (void)context;
    atomic_fetch_add(&finals, 1);
}

static int subscribes(const z_loaned_session_t *session, z_owned_subscriber_t *subscriber, const char *name,
                      void (*call)(z_loaned_sample_t *, void *), _Atomic unsigned long *counter) {
    z_view_keyexpr_t key;
    z_view_keyexpr_from_str(&key, name);
    z_owned_closure_sample_t callback;
    z_closure(&callback, call, NULL, counter);
    return z_declare_subscriber(session, subscriber, z_loan(key), z_move(callback), NULL);
}

// Publishes `count` samples on `session`, each heard by `width` subscribers that count them in `shared->taken`: never
// more than AHEAD of them on their way, so a program of one thread steps its session before a link it fills holds it.
static int publishes(const z_loaned_session_t *session, unsigned width) {
    _Atomic unsigned long *const taken = shared->taken;
    z_view_keyexpr_t key;
    z_view_keyexpr_from_str(&key, KEY_DATA);
    z_publisher_options_t options;
    z_publisher_options_default(&options);
    options.congestion_control = Z_CONGESTION_CONTROL_BLOCK;
    z_owned_publisher_t publisher;
    z_result_t rc = z_declare_publisher(session, &publisher, z_loan(key), &options);
    if (rc < 0) return fail("no publisher", rc);
    // A put before the subscriber's declaration came goes to nobody, so the first ones only ask whether it did.
    const uint64_t begin = bench_now_ns();
    unsigned long before[PEERS_MOST] = {0};
    for (unsigned i = 0; i < width; i++) before[i] = atomic_load(&taken[i]);
    for (;;) {
        unsigned heard = 0;
        for (unsigned i = 0; i < width; i++) heard += atomic_load(&taken[i]) > before[i];
        if (heard == width) break;
        if (bench_now_ns() - begin > BOUND_NS || atomic_load(&shared->failed)) return fail("nobody heard a put", 0);
        z_owned_bytes_t payload;
        z_bytes_copy_from_buf(&payload, data, 1);
        (void)z_publisher_put(z_loan(publisher), z_move(payload), NULL);
        for (int i = 0; i < 25; i++) turn();
    }
    // The puts that asked are let come, and then the count starts at one place for every subscriber.
    (void)reaches(taken, width, ~0UL, 1);
    for (unsigned i = 0; i < width; i++) atomic_store(&taken[i], 0);
    const int windows = is("put-window");
    for (unsigned long i = 0; i < count; i++) {
#if Z_FEATURE_BATCHING == 1
        if (windows && i % WINDOW == 0 && (rc = zp_batch_start(session)) < 0) return fail("no batch window", rc);
#endif
        if (is("put-worded")) {
            rc = put_plain(session, KEY_DATA, 1);
        } else {
            z_owned_bytes_t payload;
            z_bytes_copy_from_buf(&payload, data, size);
            rc = z_publisher_put(z_loan(publisher), z_move(payload), NULL);
        }
        if (rc < 0) return fail("a put was refused", rc);
#if Z_FEATURE_BATCHING == 1
        if (windows && (i % WINDOW == WINDOW - 1 || i + 1 == count) && (rc = zp_batch_stop(session)) < 0) {
            return fail("a batch window did not close", rc);
        }
#endif
        if (i % WINDOW == WINDOW - 1 && i + 1 > AHEAD) {
            const int kept = reaches(taken, width, i + 1 - AHEAD, on_group);
            if (!kept && !on_group) return fail("a sample did not come", (int)i);
        }
    }
    const int came = reaches(taken, width, count, on_group);
    z_undeclare_publisher(z_move(publisher));
    if (on_group ? least(taken, width) == 0 : !came) return fail("the samples did not come", 0);
    return 0;
}

static int echoes(const z_loaned_session_t *session) {
    const uint64_t begin = bench_now_ns();
    while (atomic_load(&shared->back) == 0) {
        if (bench_now_ns() - begin > BOUND_NS || atomic_load(&shared->failed)) return fail("nobody answered a put", 0);
        (void)put_plain(session, KEY_ASK, 0);
        for (int i = 0; i < 25; i++) turn();
    }
    (void)reaches(&shared->back, 1, ~0UL, 1);
    unsigned long lost = 0;
    for (unsigned long i = 0; i < count; i++) {
        const unsigned long before = atomic_load(&shared->back);
        const z_result_t rc = put_plain(session, KEY_ASK, 0);
        if (rc < 0) return fail("a put was refused", rc);
        lost += !reaches(&shared->back, 1, before + 1, on_group);
    }
    return lost > (on_group ? count / 2 : 0) ? fail("echoes did not come", (int)lost) : 0;
}

static int gets(const z_loaned_session_t *session) {
    z_view_keyexpr_t key;
    z_view_keyexpr_from_str(&key, KEY_ASK);
    z_owned_closure_reply_t callback;
    z_closure(&callback, on_reply, on_final, NULL);
    z_get_options_t options;
    z_get_options_default(&options);
    const unsigned long before = atomic_load(&finals);
    const z_result_t rc = z_get(session, z_loan(key), "", z_move(callback), &options);
    if (rc < 0) return fail("a get was refused", rc);
    return reaches(&finals, 1, before + 1, 0) ? 0 : fail("a get did not end", 0);
}

static int asks(void) {
    const uint64_t begin = bench_now_ns();
    for (unsigned i = 0; i < peers; i++) {
        const unsigned long before = atomic_load(&replies);
        while (atomic_load(&replies) == before) {
            if (bench_now_ns() - begin > BOUND_NS) return fail("the queryable answered nobody", 0);
            if (gets(z_loan(sessions[i]))) return 1;
            turn();
        }
    }
    const unsigned long before = atomic_load(&replies);
    for (unsigned long i = 0; i < count; i++) {
        if (gets(z_loan(sessions[i % peers]))) return 1;
    }
    const unsigned long answered = atomic_load(&replies) - before;
    return answered < (on_group ? count / 2 : count) ? fail("replies did not come", (int)answered) : 0;
}

static int declares(const z_loaned_session_t *session, unsigned long i) {
    char name[32];
    snprintf(name, sizeof name, "scene/of/%lu/*", i % 7);
    z_view_keyexpr_t key;
    z_view_keyexpr_from_str(&key, name);
    static _Atomic unsigned long ignored;
    z_owned_subscriber_t subscriber;
    z_result_t rc = subscribes(session, &subscriber, name, on_data, &ignored);
    if (rc < 0) return fail("no subscriber", rc);
    z_owned_publisher_t publisher;
    rc = z_declare_publisher(session, &publisher, z_loan(key), NULL);
    if (rc < 0) return fail("no publisher", rc);
    z_owned_closure_query_t callback;
    z_closure(&callback, on_query_ignored, NULL, NULL);
    z_owned_queryable_t queryable;
    rc = z_declare_queryable(session, &queryable, z_loan(key), z_move(callback), NULL);
    if (rc < 0) return fail("no queryable", rc);
    z_undeclare_queryable(z_move(queryable));
    z_undeclare_publisher(z_move(publisher));
    z_undeclare_subscriber(z_move(subscriber));
    return 0;
}

static int tokens(void) {
    for (unsigned long i = 0; i < count; i++) {
        char name[32];
        snprintf(name, sizeof name, KEY_TOKEN "/%lu", i % 5);
        z_view_keyexpr_t key;
        z_view_keyexpr_from_str(&key, name);
        z_owned_liveliness_token_t token;
        const unsigned long before = atomic_load(&shared->tokens);
        const z_result_t rc = z_liveliness_declare_token(z_loan(sessions[i % peers]), &token, z_loan(key), NULL);
        if (rc < 0) return fail("no token", rc);
        if (!reaches(&shared->tokens, 1, before + 1, 0)) return fail("a token was not heard", (int)i);
        z_liveliness_undeclare_token(z_move(token));
        if (!reaches(&shared->tokens, 1, before + 2, 0)) return fail("a token's end was not heard", (int)i);
    }
    return 0;
}

static int hub(void) {
    z_result_t rc = open_session(&sessions[0], 1);
    if (rc < 0) return fail("the hub did not open", rc);
    opened = 1;
    const z_loaned_session_t *session = z_loan(sessions[0]);
    z_owned_subscriber_t subscriber;
    z_owned_queryable_t queryable;
    const int publishing = is("fan-out");
    const int subscribing = !strncmp(operation, "put", 3) || is("echo") || is("token");
    if (is("token")) {
        z_view_keyexpr_t key;
        z_view_keyexpr_from_str(&key, KEY_TOKEN "/*");
        z_owned_closure_sample_t callback;
        z_closure(&callback, on_data, NULL, &shared->tokens);
        rc = z_liveliness_declare_subscriber(session, &subscriber, z_loan(key), z_move(callback), NULL);
    } else if (is("echo")) {
        rc = subscribes(session, &subscriber, KEY_ASK, on_echo, NULL);
    } else if (subscribing) {
        rc = subscribes(session, &subscriber, KEY_DATA, on_data, &shared->taken[0]);
    } else if (is("get")) {
        z_view_keyexpr_t key;
        z_view_keyexpr_from_str(&key, KEY_ASK);
        z_owned_closure_query_t callback;
        z_closure(&callback, on_query, NULL, NULL);
        rc = z_declare_queryable(session, &queryable, z_loan(key), z_move(callback), NULL);
    }
    if (rc < 0) return fail("the hub declared nothing", rc);
    atomic_store(&shared->ready, 1);
    int failed = 0;
    if (publishing) {
        if (!raised(&shared->peers_ready)) return fail("the peers did not come", 0);
        failed = publishes(session, peers);
        atomic_store(&shared->ended, 1);
    } else {
        while (!atomic_load(&shared->ended) && !atomic_load(&shared->failed)) turn();
    }
    if (subscribing) z_undeclare_subscriber(z_move(subscriber));
    if (is("get")) z_undeclare_queryable(z_move(queryable));
    z_drop(z_move(sessions[0]));
    return failed;
}

static int opens(void) {
    for (unsigned long i = 0; i < count; i++) {
        z_owned_session_t *session = &sessions[i % peers];
        const z_result_t rc = open_session(session, 0);
        if (rc < 0) return fail("an open was refused", rc);
        z_drop(z_move(*session));
    }
    return 0;
}

static int drive(void) {
    if (!raised(&shared->ready)) return fail("the hub was not ready", 0);
    if (is("open")) return opens();
    for (; opened < peers; opened++) {
        const z_result_t rc = open_session(&sessions[opened], 0);
        if (rc < 0) return fail("a peer did not open", rc);
    }
    if (on_group && !bench_wait_members(z_loan(sessions[0]), 30, 1)) return fail("no member was heard", 0);
    z_owned_subscriber_t subscribers[PEERS_MOST];
    const int subscribing = is("fan-out") || is("echo");
    for (unsigned i = 0; subscribing && i < peers; i++) {
        _Atomic unsigned long *counter = is("echo") ? &shared->back : &shared->taken[i];
        const z_result_t rc = subscribes(z_loan(sessions[i]), &subscribers[i], is("echo") ? KEY_BACK : KEY_DATA,
                                         on_data, counter);
        if (rc < 0) return fail("a peer declared no subscriber", rc);
        // The echo of one peer is asked for and counted alone.
        if (is("echo")) break;
    }
    int failed = 0;
    if (is("fan-out")) {
        atomic_store(&shared->peers_ready, 1);
        if (!raised(&shared->ended)) failed = fail("the hub's samples did not end", 0);
    } else if (is("echo")) {
        failed = echoes(z_loan(sessions[0]));
    } else if (is("get")) {
        failed = asks();
    } else if (is("token")) {
        failed = tokens();
    } else {
        for (unsigned i = 0; !failed && i < peers && !is("declare"); i++) {
            failed = publishes(z_loan(sessions[i]), 1);
        }
        for (unsigned long i = 0; !failed && i < count && is("declare"); i++) {
            failed = declares(z_loan(sessions[i % peers]), i);
        }
    }
    for (unsigned i = 0; subscribing && i < (is("echo") ? 1 : peers); i++) z_undeclare_subscriber(z_move(subscribers[i]));
    for (unsigned i = 0; i < peers; i++) z_drop(z_move(sessions[i]));
    return failed;
}

static struct shared *map_shared(int fd) {
    void *at = mmap(NULL, sizeof(struct shared), PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
    return at == MAP_FAILED ? NULL : at;
}

// A port of the loopback nothing holds now, of the kind the scene's endpoint is; 0 without one.
static int free_port(void) {
    struct sockaddr_in at = {.sin_family = AF_INET, .sin_addr.s_addr = htonl(INADDR_LOOPBACK)};
    socklen_t length = sizeof at;
    const int probe = socket(AF_INET, on_group ? SOCK_DGRAM : SOCK_STREAM, 0);
    const int held = probe >= 0 && bind(probe, (struct sockaddr *)&at, sizeof at) == 0 &&
                     getsockname(probe, (struct sockaddr *)&at, &length) == 0;
    if (probe >= 0) close(probe);
    return held ? ntohs(at.sin_port) : 0;
}

int main(int argc, char **argv) {
    static const char *const OPERATIONS[] = {"put", "put-window", "put-worded", "fan-out", "echo",
                                             "get", "declare",    "token",      "open"};
    const int is_hub = argc == 8 && strcmp(argv[6], HUB_WORD) == 0;
    int known = 0;
    for (size_t i = 0; argc >= 6 && i < sizeof OPERATIONS / sizeof *OPERATIONS; i++) {
        known |= strcmp(argv[1], OPERATIONS[i]) == 0;
    }
    if ((argc != 6 && !is_hub) || !known) {
        printf("usage: profile_scene OPERATION tcp|multicast SIZE PEERS COUNT\n");
        return 2;
    }
    operation = argv[1];
    on_group = strcmp(argv[2], "multicast") == 0;
    size = strtoul(argv[3], NULL, 10);
    peers = (unsigned)strtoul(argv[4], NULL, 10);
    count = strtoul(argv[5], NULL, 10);
    if (size < 1 || size > SIZE_MOST || peers < 1 || peers > PEERS_MOST || count < 1) {
        printf("profile_scene: a size of 1 to %d, 1 to %d peers and a count\n", SIZE_MOST, PEERS_MOST);
        return 2;
    }
    data = calloc(size > 16 ? size : 16, 1);
    const int fd = is_hub ? atoi(argv[7]) : memfd_create("profile_scene", 0);
    if (data == NULL || fd < 0 || (!is_hub && ftruncate(fd, sizeof(struct shared)) != 0) ||
        (shared = map_shared(fd)) == NULL) {
        printf("profile_scene: no memory\n");
        return 1;
    }
    if (!is_hub && (shared->port = free_port()) == 0) return fail("no free port", 0);
    snprintf(endpoint, sizeof endpoint, on_group ? "udp/224.0.0.225:%d#iface=lo" : "tcp/127.0.0.1:%d", shared->port);
    if (is_hub) return hub();
    char number[16];
    snprintf(number, sizeof number, "%d", fd);
    const pid_t child = fork();
    if (child < 0) return fail("no second process", 0);
    if (child == 0) {
        char *const again[] = {argv[0], argv[1], argv[2], argv[3], argv[4], argv[5], HUB_WORD, number, NULL};
        execv("/proc/self/exe", again);
        _exit(127);
    }
    const int failed = drive();
    atomic_store(&shared->ended, 1);
    int status = 0;
    if (waitpid(child, &status, 0) != child || !WIFEXITED(status) || WEXITSTATUS(status) != 0) {
        return fail("the hub ended badly", status);
    }
    if (failed) return 1;
    printf("profile_scene: %s %s %zu bytes, %u peers, %lu times\n", operation, argv[2], size, peers, count);
    return 0;
}
