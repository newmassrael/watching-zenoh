/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * The libFuzzer target of a peer's bytes into the package library itself: the DLL as the
 * package build links it, built under AddressSanitizer with the fuzzer's coverage
 * (scripts/lib/pico_windows_fuzz.py), driven by a C program as a C program drives it.
 * A session dials over a transport this program supplies (zext_transport_*); a far end
 * this program plays answers the handshake from inside the program's send, as a stack
 * that delivers at once does; every byte the fuzzer writes then reaches the session
 * through zext_transport_received, the door a program hands the bytes of its link to.
 * The Rust target of the same name (crates/wz-fuzz/pico-ext/fuzz_targets/pico_transport.rs)
 * reads the same input against the library linked as a crate, so the two share their
 * seeds (scripts/lib/fuzz_seeds.py pico_transport).
 *
 * Input: a byte of arguments, then the units, each behind its two-byte little-endian
 * length (the framing a zenoh stream link reads; the last one cut short where the input
 * ends). Bit 0 of the arguments picks the link, a stream (tcp/) or a datagram (udp/);
 * bits 1 to 7 how many bytes of the stream each call hands in (0: one unit's). A stream
 * link is handed the stream the units make, a datagram link one unit to a datagram.
 *
 * What it holds, each a crash the fuzzer reports (abort):
 *   - the far end's handshake opens the session (a failure here is the harness's, and
 *     every input shows it);
 *   - each call of the program's answers a code its documentation states, and names a
 *     link the transport no longer holds only once the session has closed that link on
 *     the program;
 *   - bytes more than the link can ever hold at once are refused, never a single byte;
 *   - every link the session opens on the program is closed on it exactly once, no call
 *     reaches the program after its drop(context), and that drop runs once, once the
 *     session and the program have let the transport go;
 *   - every sample handed to the subscriber on ** carries a payload.
 * What the session's heap does is not read here: the DLL allocates from its own heap,
 * which the program does not see; the Rust target holds the growth.
 */

#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include <zenoh-pico.h>

#include "zext.h"

/* The far end's locators. Synthetic: no socket is opened for either. */
#define STREAM_AT "tcp/192.0.2.100:7447"
#define DATAGRAM_AT "udp/192.0.2.100:7447"

/* How long a full link is given to be read down before the rest of the input is left
 * unsent, and how long the program's drop is waited for once everything let it go. */
#define DRAIN_WAIT_MS 200
#define DROP_WAIT_MS 10000

#define MAX_LINKS 16

/* What the far end answers, in order: the InitAck to the session's InitSyn and the
 * OpenAck to its OpenSyn, the bytes of crates/wz-session-wire-fixtures
 * (craft_initack_wire_with_caps, craft_openack_wire_with_lease) the Rust target sends:
 * InitAck (S and A flags) at protocol version 0x09 from a peer of the 4-byte id
 * A0 A1 A2 A3, the resolutions the session asks (2 and 2) and a batch of 1024
 * unchanged, so nothing but the fuzzer's bytes after it can refuse the session, and
 * the 2-byte cookie C0 01; OpenAck with an initial sn of 0 and a lease of 2^32 - 1 ms,
 * past any run of an input, as the far end never speaks after what the input holds. */
static const uint8_t INIT_ACK[] = {0x40 | 0x20 | 0x01, 0x09, 0x31, 0xA0, 0xA1, 0xA2, 0xA3,
                                   2 | (2 << 2), 0x00, 0x04, 0x02, 0xC0, 0x01};
static const uint8_t OPEN_ACK[] = {0x20 | 0x02, 0xFF, 0xFF, 0xFF, 0xFF, 0x0F, 0x00};

#define FAIL(...)                                      \
    do {                                               \
        fprintf(stderr, "pico_transport: " __VA_ARGS__); \
        fprintf(stderr, "\n");                         \
        abort();                                       \
    } while (0)

/* The far end and what the session asked of the program, named `peer`: <windows.h>, which
 * zenoh-pico's Windows platform header includes, defines `far` (and `near`) to nothing. Every
 * field is under `lock`: the session calls in from its read task. */
static struct {
    z_owned_mutex_t lock;
    zext_owned_transport_t transport;
    int stream;
    zext_link_t link;
    int replies_sent;
    int opens;
    int closes;
    zext_link_t closed[MAX_LINKS];
    int closed_count;
    int drops;
    int dropped;
    int samples;
} peer;

/* Where the transport lies, freed by its drop. */
static void *peer_storage;

static void peer_lock(void) { z_mutex_lock(z_mutex_loan_mut(&peer.lock)); }
static void peer_unlock(void) { z_mutex_unlock(z_mutex_loan_mut(&peer.lock)); }

static const zext_loaned_transport_t *loan(void) { return zext_transport_loan(&peer.transport); }

/* Called with the lock held. */
static void called(const char *what) {
    if (peer.dropped) FAIL("the program's %s was called after its drop", what);
}

static int was_closed(zext_link_t link) {
    peer_lock();
    int found = 0;
    for (int i = 0; i < peer.closed_count; i++) found |= peer.closed[i] == link;
    peer_unlock();
    return found;
}

static zext_link_result_t ZEXT_CALL on_open(void *context, zext_link_t link, zext_link_kind_t kind,
                                            const char *locator) {
    (void)context;
    (void)locator;
    peer_lock();
    called("open");
    zext_link_kind_t wanted = peer.stream ? ZEXT_LINK_STREAM_DIAL : ZEXT_LINK_DATAGRAM;
    if (kind != wanted) {
        peer_unlock();
        return ZEXT_LINK_FAILED;
    }
    peer.opens++;
    peer.link = link;
    peer_unlock();
    return ZEXT_LINK_OK;
}

static zext_link_result_t ZEXT_CALL on_send(void *context, zext_link_t link, const uint8_t *data, size_t len,
                                            size_t *written) {
    (void)context;
    (void)data;
    peer_lock();
    called("send");
    int reply = peer.replies_sent < 2 ? peer.replies_sent++ : -1;
    int stream = peer.stream;
    peer_unlock();
    *written = len;
    if (reply < 0) return ZEXT_LINK_OK;
    /* Each of the session's first sends is answered by the reply it calls for, from inside
     * the send, as a stack that delivers at once answers it; on a stream behind its length. */
    const uint8_t *body = reply == 0 ? INIT_ACK : OPEN_ACK;
    size_t body_len = reply == 0 ? sizeof INIT_ACK : sizeof OPEN_ACK;
    uint8_t framed[2 + sizeof INIT_ACK];
    size_t at = 0;
    if (stream) {
        framed[at++] = (uint8_t)(body_len & 0xFF);
        framed[at++] = (uint8_t)(body_len >> 8);
    }
    memcpy(framed + at, body, body_len);
    z_result_t rc = zext_transport_received(loan(), link, framed, at + body_len, NULL);
    if (rc != Z_OK) FAIL("transport_received: the far end's reply answered %d", (int)rc);
    return ZEXT_LINK_OK;
}

static void ZEXT_CALL on_close(void *context, zext_link_t link) {
    (void)context;
    peer_lock();
    called("close");
    peer.closes++;
    for (int i = 0; i < peer.closed_count; i++) {
        if (peer.closed[i] == link) FAIL("the session closed link %llu on the program twice", (unsigned long long)link);
    }
    if (peer.closed_count == MAX_LINKS) FAIL("the session closed more than %d links", MAX_LINKS);
    peer.closed[peer.closed_count++] = link;
    peer_unlock();
}

static void ZEXT_CALL on_drop(void *context) {
    (void)context;
    free(peer_storage);
    peer_lock();
    called("drop");
    peer.drops++;
    peer.dropped = 1;
    peer_unlock();
}

static void on_sample(z_loaned_sample_t *sample, void *arg) {
    (void)arg;
    if (z_sample_payload(sample) == NULL) FAIL("a sample handed to the subscriber has no payload");
    peer_lock();
    peer.samples++;
    peer_unlock();
}

/* Hand `bytes` in on `link`: whether the link still takes bytes. A full link is given
 * DRAIN_WAIT_MS to be read down; a link the session has closed takes nothing more: it
 * answers ZEXT_ERR_LINK_CLOSED until the program's close of it returns, and
 * ZEXT_ERR_LINK_UNKNOWN after. A call of more bytes than the link's bound is refused with
 * Z_EINVAL, and again whenever it is repeated: a stream's bytes are then handed in as two
 * halves, each in turn, and a datagram is dropped, the link still taking the next one. */
static int hand_in(zext_link_t link, const uint8_t *bytes, size_t len) {
    z_clock_t start = z_clock_now();
    for (;;) {
        z_result_t rc = zext_transport_received(loan(), link, bytes, len, NULL);
        switch (rc) {
            case Z_OK:
                return 1;
            case Z_EINVAL:
                /* Every bound holds one byte at least, so a refused call is one that can be cut. */
                if (len <= 1) FAIL("transport_received: %zu byte(s) are more than link %llu can ever hold", len,
                                   (unsigned long long)link);
                if (!peer.stream) return 1;
                return hand_in(link, bytes, len / 2) && hand_in(link, bytes + len / 2, len - len / 2);
            case ZEXT_ERR_LINK_FULL:
                if (z_clock_elapsed_ms(&start) >= DRAIN_WAIT_MS) return 0;
                z_sleep_us(200);
                break;
            case ZEXT_ERR_LINK_UNKNOWN:
                if (!was_closed(link)) {
                    FAIL("transport_received: link %llu is unknown and the session never closed it on the program",
                         (unsigned long long)link);
                }
                return 0;
            case ZEXT_ERR_LINK_CLOSED:
                return 0;
            default:
                FAIL("transport_received answered %d, which its documentation does not state", (int)rc);
        }
    }
}

/* The next unit of `*rest` (`*rest_len` bytes) into `unit`, and the bytes it took with its
 * length into `*whole`; 0 when no unit is left. */
static int next_unit(const uint8_t **rest, size_t *rest_len, const uint8_t **unit, size_t *unit_len, size_t *whole) {
    if (*rest_len < 2) return 0;
    size_t len = (size_t)(*rest)[0] | ((size_t)(*rest)[1] << 8);
    size_t body = *rest_len - 2;
    if (len > body) len = body;
    *unit = *rest + 2;
    *unit_len = len;
    *whole = 2 + len;
    *rest += 2 + len;
    *rest_len -= 2 + len;
    return 1;
}

static int peer_read(const int *field) {
    peer_lock();
    int value = *field;
    peer_unlock();
    return value;
}

/* The DLL's coverage: the bounds of its counters and of the table of their addresses, exported by
 * the instrumented link alone (BOUNDS of scripts/lib/pico_windows_fuzz.py). Each start is a 64-bit
 * word before the first entry. */
__declspec(dllimport) extern const uint64_t wz_fuzz_counters_start;
__declspec(dllimport) extern const uint64_t wz_fuzz_counters_stop;
__declspec(dllimport) extern const uint64_t wz_fuzz_pcs_start;
__declspec(dllimport) extern const uint64_t wz_fuzz_pcs_stop;

/* The fuzzer's own, by which an image's constructor hands it that coverage. */
void __sanitizer_cov_8bit_counters_init(uint8_t *start, uint8_t *stop);
void __sanitizer_cov_pcs_init(const uintptr_t *start, const uintptr_t *stop);

/* Hands the fuzzer the DLL's coverage, before it reads what it was given: the DLL's constructors ran
 * before this program's start, when the sanitizer's runtime did not yet pass their calls on. */
int LLVMFuzzerInitialize(int *argc, char ***argv) {
    (void)argc;
    (void)argv;
    uintptr_t counters = (uintptr_t)(&wz_fuzz_counters_start + 1);
    uintptr_t counters_end = (uintptr_t)&wz_fuzz_counters_stop;
    uintptr_t pcs = (uintptr_t)(&wz_fuzz_pcs_start + 1);
    uintptr_t pcs_end = (uintptr_t)&wz_fuzz_pcs_stop;
    /* A counter is a byte; its entry in the table is its address and its flags. */
    if (counters_end <= counters || pcs_end <= pcs ||
        counters_end - counters != (pcs_end - pcs) / (2 * sizeof(uintptr_t))) {
        FAIL("the DLL's coverage is not whole: %llu bytes of counters, %llu bytes of their addresses",
             (unsigned long long)(counters_end - counters), (unsigned long long)(pcs_end - pcs));
    }
    __sanitizer_cov_8bit_counters_init((uint8_t *)counters, (uint8_t *)counters_end);
    __sanitizer_cov_pcs_init((const uintptr_t *)pcs, (const uintptr_t *)pcs_end);
    return 0;
}

int LLVMFuzzerTestOneInput(const uint8_t *data, size_t size) {
    uint8_t args = size > 0 ? data[0] : 0;
    const uint8_t *input = size > 0 ? data + 1 : data;
    size_t input_len = size > 0 ? size - 1 : 0;
    size_t chunk = (size_t)(args >> 1);

    memset(&peer, 0, sizeof peer);
    z_mutex_init(&peer.lock);
    peer.stream = (args & 1) == 0;

    zext_transport_t calls;
    memset(&calls, 0, sizeof calls);
    calls.struct_size = sizeof calls;
    calls.open = on_open;
    calls.send = on_send;
    calls.close = on_close;
    calls.drop = on_drop;
    size_t storage_len = 0;
    if (zext_transport_storage_size(&storage_len) != Z_OK) FAIL("zext_transport_storage_size");
    peer_storage = malloc(storage_len);
    if (zext_transport_new_in(&peer.transport, peer_storage, storage_len, &calls) != Z_OK) {
        FAIL("zext_transport_new_in");
    }

    z_owned_config_t config;
    if (z_config_default(&config) != Z_OK) FAIL("z_config_default");
    if (zp_config_insert(z_config_loan_mut(&config), Z_CONFIG_CONNECT_KEY, peer.stream ? STREAM_AT : DATAGRAM_AT) !=
        Z_OK) {
        FAIL("zp_config_insert");
    }
    if (zext_config_set_transport(z_config_loan_mut(&config), loan()) != Z_OK) FAIL("zext_config_set_transport");
    z_owned_session_t session;
    z_result_t rc = z_open(&session, z_config_move(&config), NULL);
    if (rc != Z_OK) FAIL("the far end's handshake does not open the session (%d): the harness is wrong", (int)rc);

    z_owned_closure_sample_t closure;
    z_closure_sample(&closure, on_sample, NULL, NULL);
    z_view_keyexpr_t every;
    z_view_keyexpr_from_str(&every, "**");
    rc = z_declare_background_subscriber(z_session_loan(&session), z_view_keyexpr_loan(&every),
                                         z_closure_sample_move(&closure), NULL);
    if (rc != Z_OK) FAIL("the subscriber on ** is refused (%d)", (int)rc);

    peer_lock();
    zext_link_t link = peer.link;
    peer_unlock();
    const uint8_t *rest = input;
    size_t rest_len = input_len;
    const uint8_t *unit;
    size_t unit_len, whole;
    if (peer.stream && chunk > 0) {
        for (size_t at = 0; at < input_len; at += chunk) {
            size_t n = input_len - at < chunk ? input_len - at : chunk;
            if (!hand_in(link, input + at, n)) break;
        }
    } else if (peer.stream) {
        /* Each unit with its length, as the stream carries it. */
        const uint8_t *from = rest;
        while (next_unit(&rest, &rest_len, &unit, &unit_len, &whole)) {
            if (!hand_in(link, from, whole)) break;
            from = rest;
        }
    } else {
        while (next_unit(&rest, &rest_len, &unit, &unit_len, &whole)) {
            if (!hand_in(link, unit, unit_len)) break;
        }
    }
    /* The read task is given a moment to read what was handed in before the session closes. */
    z_sleep_ms(1);

    z_close(z_session_loan_mut(&session), NULL);
    z_session_drop(z_session_move(&session));
    zext_transport_drop(zext_transport_move(&peer.transport));
    z_clock_t let_go = z_clock_now();
    while (peer_read(&peer.drops) == 0) {
        if (z_clock_elapsed_ms(&let_go) >= DROP_WAIT_MS) FAIL("the program's drop never ran: the transport was not let go");
        z_sleep_ms(1);
    }
    if (peer_read(&peer.drops) != 1) FAIL("the program's drop ran more than once");
    if (peer_read(&peer.closes) != peer_read(&peer.opens)) {
        FAIL("the links opened on the program (%d) are not each closed once (%d)", peer_read(&peer.opens),
             peer_read(&peer.closes));
    }
    z_mutex_drop(z_mutex_move(&peer.lock));
    return 0;
}
