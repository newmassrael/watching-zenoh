/* SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * R311y587 — the C consumer the dissection ABI exists for, as a GATE.
 *
 * R311y586 proved this by hand: gcc against the header, link the cdylib, read
 * the tree. A by-hand proof is exactly the shape that rots — it is true on the
 * day it is run and silently stops being run. The Rust tests in the crate
 * cover the functions; only a real C translation unit covers the things that
 * are ONLY true across the boundary: that the header compiles, that the
 * symbols export under the names it declares, that the calling convention
 * agrees, and that a string allocated in Rust can be released from C.
 *
 * Driven by run-ci Layer C1bo. Exit 0 = pass; every failure prints what it
 * expected before returning non-zero, because a lane that fails without
 * saying why costs a whole round to diagnose.
 */
#include "wz_dissect.h"

#include <stddef.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define CHECK(cond, ...)                                                       \
    do {                                                                       \
        if (!(cond)) {                                                         \
            printf("  C1bo FAIL: ");                                           \
            printf(__VA_ARGS__);                                               \
            printf("\n");                                                      \
            return 1;                                                          \
        }                                                                      \
    } while (0)

/* R2102 -- Ethernet + IPv4 + UDP carrying `payload`, built HERE in C.
 *
 * The Rust tests build the same frame from the same rules, and that is not a
 * duplicate to be factored away: the point of this file is that a C
 * translation unit can drive the live door with bytes it produced itself,
 * which is what a consumer will actually do. A fixture handed across the
 * boundary would be testing this library against its own idea of a packet.
 *
 * The IPv4 header checksum is REAL and the UDP one is left zero, which RFC 768
 * permits an IPv4 sender to do -- so this is a sender that declined rather than
 * one that got it wrong, and nothing in the report lands in the corruption
 * bucket. Returns the frame length. */
/* RFC 1071 over `n` bytes, folded onto whatever `seed` already accumulated --
 * which is what lets the TCP checksum add a pseudo-header without a second
 * implementation of the arithmetic. */
static unsigned long ones_complement(const unsigned char *b, size_t n,
                                     unsigned long seed) {
    size_t i;
    for (i = 0; i + 1 < n; i += 2) {
        seed += (unsigned long)((b[i] << 8) | b[i + 1]);
    }
    if (n & 1) {
        seed += (unsigned long)(b[n - 1] << 8);
    }
    return seed;
}

static unsigned short fold(unsigned long sum) {
    while (sum >> 16) {
        sum = (sum & 0xFFFF) + (sum >> 16);
    }
    return (unsigned short)((~sum) & 0xFFFF);
}

/* The Ethernet + IPv4 head both builders share. `proto` is 17 or 6, `paylen`
 * is what follows the IP header. Returns the offset of the transport header. */
static size_t ipv4_head(unsigned char *out, unsigned char proto, size_t paylen) {
    unsigned short ck;
    memset(out, 0, 64);
    out[12] = 0x08; /* ethertype IPv4 */
    out[13] = 0x00;
    out[14] = 0x45; /* v4, IHL 5 */
    out[16] = (unsigned char)((20 + paylen) >> 8);
    out[17] = (unsigned char)((20 + paylen) & 0xFF);
    out[22] = 64; /* TTL */
    out[23] = proto;
    out[26] = 10; /* 10.0.0.1 */
    out[27] = 0;
    out[28] = 0;
    out[29] = 1;
    out[30] = 10; /* 10.0.0.2 */
    out[31] = 0;
    out[32] = 0;
    out[33] = 2;
    ck = fold(ones_complement(out + 14, 20, 0));
    out[24] = (unsigned char)(ck >> 8);
    out[25] = (unsigned char)(ck & 0xFF);
    return 34;
}

static size_t udp_keepalive_frame(unsigned char *out) {
    static const unsigned char payload[1] = {0x04}; /* a whole KeepAlive */
    size_t n = ipv4_head(out, 17, 8 + sizeof payload);

    /* UDP: 7447 both ways. The checksum is left ZERO deliberately -- RFC 768
     * lets an IPv4 sender decline it, so this is a sender that declined rather
     * than one that got it wrong, and nothing lands in the corruption bucket.
     * IPv4 and TCP have no such form, which is why theirs are computed. */
    out[n + 0] = 0x1D;
    out[n + 1] = 0x17;
    out[n + 2] = 0x1D;
    out[n + 3] = 0x17;
    out[n + 5] = (unsigned char)(8 + sizeof payload);
    n += 8;

    memcpy(out + n, payload, sizeof payload);
    n += sizeof payload;
    return n < 60 ? 60 : n; /* Ethernet's minimum frame. */
}

/* R2102 -- the same message on a STREAM link, which is a different message
 * LIST and a different coordinate space. Having both in this file is what
 * makes the `origin` and `anchor_space` fields discriminating here: a test
 * that only ever saw datagrams would pass against a library that answered one
 * constant for every message. */
static size_t tcp_frame_with(unsigned char *out, unsigned long seq,
                             const unsigned char *payload, size_t paylen) {
    unsigned long sum;
    unsigned short ck;
    size_t n = ipv4_head(out, 6, 20 + paylen);

    out[n + 0] = 0x04; /* source port 1111 */
    out[n + 1] = 0x57;
    out[n + 2] = 0x1D; /* destination port 7447 */
    out[n + 3] = 0x17;
    out[n + 4] = (unsigned char)((seq >> 24) & 0xFF);
    out[n + 5] = (unsigned char)((seq >> 16) & 0xFF);
    out[n + 6] = (unsigned char)((seq >> 8) & 0xFF);
    out[n + 7] = (unsigned char)(seq & 0xFF);
    out[n + 12] = 5 << 4; /* data offset */
    out[n + 13] = 0x10;   /* ACK */
    out[n + 15] = 64;     /* window */
    memcpy(out + n + 20, payload, paylen);

    /* The pseudo-header, then the segment, through the same accumulator. */
    sum = ones_complement(out + 26, 8, 0); /* src + dst addresses */
    sum += 6;                              /* protocol */
    sum += 20 + paylen;                    /* TCP length */
    ck = fold(ones_complement(out + n, 20 + paylen, sum));
    out[n + 16] = (unsigned char)(ck >> 8);
    out[n + 17] = (unsigned char)(ck & 0xFF);

    n += 20 + paylen;
    return n < 60 ? 60 : n;
}

/* R2102 -- ONE KeepAlive on a stream link. A zenoh stream frames each unit
 * with a 2-byte little-endian length prefix, so one KeepAlive on the wire is
 * 01 00 04. */
static size_t tcp_keepalive_frame(unsigned char *out, unsigned long seq) {
    static const unsigned char payload[3] = {0x01, 0x00, 0x04};
    return tcp_frame_with(out, seq, payload, sizeof payload);
}

/* R2205 -- TWO KeepAlives in ONE framing unit, which is what a BATCH is on the
 * wire: one length prefix declaring two, and two messages behind it. The byte
 * door's whole contract about where a message's slice ENDS is only visible on
 * a unit that holds more than one. */
static size_t tcp_batch_frame(unsigned char *out, unsigned long seq) {
    static const unsigned char payload[4] = {0x02, 0x00, 0x04, 0x04};
    return tcp_frame_with(out, seq, payload, sizeof payload);
}

/* R2102 -- the LIVE door, driven from C.
 *
 * Split out of main because it is a whole capability rather than one more
 * call: a handle that survives between calls, packets fed one at a time, and
 * records taken into a buffer THIS translation unit declared on its own stack.
 * That last part is the half no Rust test can make -- the struct layout under
 * test is the one the C compiler computed from the header, not the one Rust
 * computed from its own definition. If the two ever disagree, this is where it
 * shows. */
static int check_live_door(void) {
    wz_dissect_live *h = NULL;
    unsigned char frame[64];
    size_t frame_len;
    wz_dissect_record records[8];
    size_t written = 999;
    size_t i;
    uint64_t datagram_list = 0;
    int rc;

    /* THE LAYOUT, computed by the C compiler from this header. The Rust side
     * asserts the same numbers from its own definition. Both have to be edited
     * to change the layout, which is the point -- this is the one output of
     * this library that is raw memory, so a field inserted or widened gives a
     * consumer plausible garbage with no error anywhere. */
    CHECK(sizeof(wz_dissect_record) == 56,
          "the record is %zu bytes, expected 56", sizeof(wz_dissect_record));
    CHECK(offsetof(wz_dissect_record, ts_ns) == 0, "ts_ns offset");
    CHECK(offsetof(wz_dissect_record, flow_id) == 8, "flow_id offset");
    CHECK(offsetof(wz_dissect_record, list_id) == 16, "list_id offset");
    CHECK(offsetof(wz_dissect_record, anchor) == 24, "anchor offset");
    CHECK(offsetof(wz_dissect_record, unit_len) == 32, "unit_len offset");
    CHECK(offsetof(wz_dissect_record, batch_index) == 40, "batch_index offset");
    CHECK(offsetof(wz_dissect_record, unit_offset) == 44, "unit_offset offset");
    CHECK(offsetof(wz_dissect_record, direction) == 48, "direction offset");
    CHECK(offsetof(wz_dissect_record, anchor_space) == 49, "anchor_space offset");
    CHECK(offsetof(wz_dissect_record, origin) == 50, "origin offset");
    CHECK(offsetof(wz_dissect_record, kind) == 51, "kind offset");
    CHECK(offsetof(wz_dissect_record, flags) == 52, "flags offset");

    /* An unknown preset is REFUSED. A consumer that believes it asked for a
     * ceiling must not be handed an unbounded read of a link that never ends. */
    rc = wz_dissect_live_open(9, &h);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "unknown preset rc=%d", rc);
    CHECK(h == NULL, "a refused open handed back a handle");

    rc = wz_dissect_live_open(WZ_DISSECT_LIMITS_LIVE_TAP, &h);
    CHECK(rc == WZ_DISSECT_OK, "live_open rc=%d", rc);
    CHECK(h != NULL, "OK came back with no handle");

    /* (ABI 71) No packet yet, so no instant is settled: the sentinel, not 0. */
    {
        uint64_t settled = 0;
        rc = wz_dissect_live_settled_ns(h, &settled);
        CHECK(rc == WZ_DISSECT_OK, "live_settled_ns rc=%d", rc);
        CHECK(settled == WZ_DISSECT_NO_TIMESTAMP, "settled=%llu before any packet",
              (unsigned long long)settled);
    }

    /* THE HANDLE OUTLIVES THE CALL, which is the revision this ABI made. Three
     * packets, three separate calls, one dissection. */
    frame_len = udp_keepalive_frame(frame);
    for (i = 0; i < 3; i++) {
        rc = wz_dissect_live_push(h, 1 /* ETHERNET */,
                                  (uint64_t)(i + 1) * 1000000u, frame, frame_len);
        CHECK(rc == WZ_DISSECT_OK, "live_push %zu rc=%d", i, rc);
    }

    /* A packet on a link this build cannot read is COUNTED, not refused: a tap
     * sees whatever the interface gives it. */
    rc = wz_dissect_live_push(h, 0xDEAD, WZ_DISSECT_NO_TIMESTAMP, frame, frame_len);
    CHECK(rc == WZ_DISSECT_OK, "an unreadable link type must not be an error: %d", rc);

    rc = wz_dissect_live_drain(h, records, 8, &written);
    CHECK(rc == WZ_DISSECT_OK, "live_drain rc=%d", rc);
    CHECK(written == 3, "expected 3 records across 3 pushes, got %zu", written);

    for (i = 0; i < written; i++) {
        CHECK(records[i].kind == WZ_DISSECT_KIND_KEEPALIVE,
              "record %zu kind=%u, expected KEEPALIVE", i,
              (unsigned)records[i].kind);
        CHECK(records[i].origin == WZ_DISSECT_ORIGIN_DATAGRAM,
              "record %zu origin=%u, expected DATAGRAM", i,
              (unsigned)records[i].origin);
        CHECK(records[i].anchor_space == WZ_DISSECT_ANCHOR_PACKET,
              "a datagram message anchors to a packet index");
        /* The push ordinal IS the anchor, and asserting the SEQUENCE is what
         * separates a live handle from a door that re-dissected per call: the
         * latter would answer 0 every time. */
        CHECK(records[i].anchor == (uint64_t)i, "record %zu anchor=%llu", i,
              (unsigned long long)records[i].anchor);
        CHECK(records[i].ts_ns == (uint64_t)(i + 1) * 1000000u,
              "record %zu ts_ns=%llu", i, (unsigned long long)records[i].ts_ns);
        CHECK(records[i].flags == 0, "an ordinary KeepAlive flags nothing");
        CHECK(records[i].flow_id == records[0].flow_id,
              "one conversation must carry one flow id");
        CHECK(records[i].list_id == records[0].list_id,
              "and one message LIST must carry one coordinate space");
    }
    /* The two ids come off ONE counter, so they cannot collide by accident --
     * a consumer that read the wrong field would otherwise get a plausible
     * answer for as long as both happened to be small. */
    CHECK(records[0].flow_id != records[0].list_id,
          "flow_id and list_id must never be the same number: %llu",
          (unsigned long long)records[0].flow_id);
    datagram_list = records[0].list_id;

    /* A drained message must not come back. A watermark that did not advance
     * would hand the same three over forever, which a consumer reads as the
     * link repeating itself. */
    written = 999;
    rc = wz_dissect_live_drain(h, records, 8, &written);
    CHECK(rc == WZ_DISSECT_OK, "second live_drain rc=%d", rc);
    CHECK(written == 0, "a drained message came back: %zu", written);

    /* Nothing was discarded, so nothing may be reported lost. */
    CHECK(wz_dissect_live_lost(h) == 0, "lost=%llu with no ceiling reached",
          (unsigned long long)wz_dissect_live_lost(h));

    /* (ABI 71) A datagram is read whole, so nothing is in progress and the
     * settled instant is the latest instant pushed; the unstamped push moved
     * nothing. */
    {
        uint64_t settled = 0;
        rc = wz_dissect_live_settled_ns(h, &settled);
        CHECK(rc == WZ_DISSECT_OK, "live_settled_ns rc=%d", rc);
        CHECK(settled == 3000000u, "settled=%llu, expected the third push's",
              (unsigned long long)settled);
    }

    /* A SHORT BUFFER takes a prefix and leaves the rest, in order. This is the
     * contract a consumer loops on, and the failure it rules out costs data
     * rather than time: a drain that advanced past records it did not write
     * would lose them while every count downstream still looked plausible. */
    for (i = 0; i < 2; i++) {
        rc = wz_dissect_live_push(h, 1, WZ_DISSECT_NO_TIMESTAMP, frame, frame_len);
        CHECK(rc == WZ_DISSECT_OK, "live_push rc=%d", rc);
    }
    written = 999;
    rc = wz_dissect_live_drain(h, records, 1, &written);
    CHECK(rc == WZ_DISSECT_OK, "short live_drain rc=%d", rc);
    CHECK(written == 1, "a buffer of one takes exactly one, got %zu", written);
    CHECK(records[0].anchor == 4, "the older of the two first, got %llu",
          (unsigned long long)records[0].anchor);
    /* A push with NO clock reading leaves the observer's clock WHERE IT STOOD,
     * so this record carries the last instant that was supplied (3 ms, from the
     * third push above) rather than the sentinel. That is the honest answer and
     * a consumer has to know it: `ts_ns` is when this reader's clock last
     * moved, not a per-packet stamp it invented. The sentinel means the clock
     * was NEVER set -- checked below, on a handle where it never was. */
    CHECK(records[0].ts_ns == 3000000u,
          "a timestamp-less push must leave the clock where it stood, got %llu",
          (unsigned long long)records[0].ts_ns);
    written = 999;
    rc = wz_dissect_live_drain(h, records, 8, &written);
    CHECK(rc == WZ_DISSECT_OK, "remainder live_drain rc=%d", rc);
    CHECK(written == 1, "the remainder is one record, got %zu", written);
    CHECK(records[0].anchor == 5, "and it is the one left behind, got %llu",
          (unsigned long long)records[0].anchor);

    /* R2453 (open-debt item 700) — THE ANALYSIS PLANES, off the handle this
     * consumer has been feeding a packet at a time. Before this door a C
     * program could learn that a message arrived and could not learn which key
     * carried it without handing a whole container to a different family.
     *
     * The document is the census document, so the same reader and the same
     * schema serve both halves -- checked by its envelope rather than by a
     * plane's contents, which the Rust side asserts in full. */
    {
        char *census = NULL;
        rc = wz_dissect_live_census(h, "", &census);
        CHECK(rc == WZ_DISSECT_OK, "live_census rc=%d", rc);
        CHECK(census != NULL, "OK must come with a string");
        CHECK(strstr(census, "\"name\":\"census\"") != NULL,
              "the live door must emit the CENSUS document: %s", census);
        CHECK(strstr(census, "\"planes\":[") != NULL,
              "and it must carry the plane list: %s", census);
        /* Census revision 25: what the planes folded, and how much of it the
         * lists no longer hold, which a handle's census goes on counting. */
        CHECK(strstr(census, "\"observed\":{\"messages\":") != NULL,
              "and it must say what it observed: %s", census);
        CHECK(strstr(census, "\"trimmed\":") != NULL,
              "including what was trimmed of it: %s", census);
        CHECK(strstr(census, "\"unobserved\":") != NULL,
              "and what left before it was folded: %s", census);
        wz_dissect_string_free(census);

        /* An empty selector is the identity; a broken one is refused BY NAME
         * and hands back nothing, exactly as the container doors do. */
        census = NULL;
        rc = wz_dissect_live_census(h, "kind ==", &census);
        CHECK(rc == WZ_DISSECT_ERR_SELECTOR, "a bad selector rc=%d", rc);
        CHECK(census == NULL, "a refused selector must not allocate");

        /* Declaring the feed over is a separate call, so drawing a window
         * cannot spend a gap's patience by accident. Null is a no-op. */
        wz_dissect_live_end(NULL);
        wz_dissect_live_end(h);
        rc = wz_dissect_live_census(h, "", &census);
        CHECK(rc == WZ_DISSECT_OK, "live_census after end rc=%d", rc);
        wz_dissect_string_free(census);
    }

    /* (ABI 23) -- WHAT THIS HANDLE STILL HOLDS. Five keepalives went in above
     * (three, then two), one packet on an unreadable link was skipped, and two
     * drains handed the five out. A drain reads and removes nothing, so the
     * window still holds all five, and the oldest instant is the first push's
     * 1 ms -- the same number the first record's ts_ns carried. */
    {
        char *retention = NULL;
        rc = wz_dissect_live_retention(h, &retention);
        CHECK(rc == WZ_DISSECT_OK, "live_retention rc=%d", rc);
        CHECK(retention != NULL, "OK must come with a string");
        CHECK(strstr(retention,
                     "\"held\":{\"frames\":5,\"scouting\":0,\"serial_frames\":0,"
                     "\"skipped\":1,") != NULL,
              "five held though all were drained, one skipped: %s", retention);
        CHECK(strstr(retention, "\"oldest_ts_ns\":1000000}") != NULL,
              "the oldest instant is the first push, in a record's unit: %s",
              retention);
        CHECK(strstr(retention, "\"frames_per_flow\":10000") != NULL,
              "the live-tap ceiling is named beside what is held: %s", retention);
        wz_dissect_string_free(retention);

        retention = NULL;
        rc = wz_dissect_live_retention(NULL, &retention);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && retention == NULL,
              "null handle retention rc=%d", rc);
        rc = wz_dissect_live_retention(h, NULL);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null out retention rc=%d", rc);
    }

    /* (ABI 24) -- WHAT THIS HANDLE HAS LOST OR DOUBTED. The same five
     * keepalives and the one packet on an unreadable link, which the skip
     * census counts. Every push was a datagram, so the handle has held one
     * datagram flow and no stream flow: `flows_seen.stream` is 0, and the
     * retransmission count beside it is an absence and not a measurement --
     * the one thing the document exists to let a consumer say. */
    {
        char *health = NULL;
        rc = wz_dissect_live_health(h, &health);
        CHECK(rc == WZ_DISSECT_OK, "live_health rc=%d", rc);
        CHECK(health != NULL, "OK must come with a string");
        CHECK(strstr(health, "\"flows_seen\":{\"stream\":0,\"datagram\":1}") != NULL,
              "no TCP packet went in, so the stream table never held a flow: %s",
              health);
        CHECK(strstr(health, "\"retransmits\":0") != NULL,
              "the counter is there and zero: %s", health);
        CHECK(strstr(health, "\"unsupported_link_type\":1") != NULL,
              "the unreadable packet is in the summary's own skip census: %s",
              health);
        /* (health revision 2) -- the sequence group over the datagram links
         * alone. A keepalive carries no sequence number, so the group is all
         * zeros here, and it is there: a consumer's field lookup never
         * depends on whether the capture held a numbered frame. */
        CHECK(strstr(health,
                     "\"datagram_sequence\":{\"frames\":0,\"missing\":0,"
                     "\"gaps\":0,\"duplicates\":0,\"out_of_window\":0,"
                     "\"without_resolution\":0,\"reordered\":0,"
                     "\"unfilled\":0,\"pending\":0,\"untracked\":0}") != NULL,
              "the datagram-only sequence group is missing or moved: %s",
              health);
        wz_dissect_string_free(health);

        health = NULL;
        rc = wz_dissect_live_health(NULL, &health);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && health == NULL,
              "null handle health rc=%d", rc);
        rc = wz_dissect_live_health(h, NULL);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null out health rc=%d", rc);
    }

    /* Nulls are refused before anything is dereferenced. A panic unwinding
     * across extern "C" is undefined behaviour and these are the calls that
     * would trip it. */
    rc = wz_dissect_live_census(NULL, "", NULL);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null handle census rc=%d", rc);
    rc = wz_dissect_live_push(NULL, 1, 0, frame, frame_len);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null handle push rc=%d", rc);
    rc = wz_dissect_live_push(h, 1, 0, NULL, 0);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null bytes push rc=%d", rc);
    rc = wz_dissect_live_drain(h, NULL, 8, &written);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null buffer drain rc=%d", rc);
    rc = wz_dissect_live_drain(h, records, 8, NULL);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null written drain rc=%d", rc);
    rc = wz_dissect_live_open(WZ_DISSECT_LIMITS_LIVE_TAP, NULL);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null out open rc=%d", rc);
    CHECK(wz_dissect_live_lost(NULL) == 0, "a null handle has lost nothing");
    {
        uint64_t settled = 7;
        rc = wz_dissect_live_settled_ns(NULL, &settled);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null handle settled rc=%d", rc);
        CHECK(settled == 7, "a refused call wrote the instant");
        rc = wz_dissect_live_settled_ns(h, NULL);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null out settled rc=%d", rc);
    }

    /* Closing null is a no-op, so a cleanup path needs no guard of its own. */
    wz_dissect_live_close(NULL);
    wz_dissect_live_close(h);

    /* A HANDLE WHOSE CLOCK WAS NEVER SET reports the sentinel, and the sentinel
     * is not zero -- zero is a legal instant, and a tap whose clock starts at
     * its own zero must not be reported as a tap with no clock at all. A fresh
     * handle, because on the one above the clock HAD been set and the value
     * would be that reading rather than this distinction. */
    h = NULL;
    rc = wz_dissect_live_open(WZ_DISSECT_LIMITS_NONE, &h);
    CHECK(rc == WZ_DISSECT_OK, "second live_open rc=%d", rc);
    rc = wz_dissect_live_push(h, 1, WZ_DISSECT_NO_TIMESTAMP, frame, frame_len);
    CHECK(rc == WZ_DISSECT_OK, "clockless push rc=%d", rc);
    written = 999;
    rc = wz_dissect_live_drain(h, records, 8, &written);
    CHECK(rc == WZ_DISSECT_OK, "clockless drain rc=%d", rc);
    CHECK(written == 1, "expected one record, got %zu", written);
    CHECK(records[0].ts_ns == WZ_DISSECT_NO_TIMESTAMP,
          "a clock that was never set must report as never set, got %llu",
          (unsigned long long)records[0].ts_ns);

    /* A STREAM message on the same handle: a different list, a different
     * coordinate space, and a different flow. Without this arm the `origin` and
     * `anchor_space` assertions above would pass against a library that
     * answered one constant for every message -- a datagram-only test cannot
     * tell a discriminator from a default. */
    frame_len = tcp_keepalive_frame(frame, 1000);
    rc = wz_dissect_live_push(h, 1, 5000000u, frame, frame_len);
    CHECK(rc == WZ_DISSECT_OK, "tcp push rc=%d", rc);
    written = 999;
    rc = wz_dissect_live_drain(h, records, 8, &written);
    CHECK(rc == WZ_DISSECT_OK, "tcp drain rc=%d", rc);
    CHECK(written == 1, "a stream KeepAlive is one message, got %zu", written);
    CHECK(records[0].kind == WZ_DISSECT_KIND_KEEPALIVE, "kind=%u",
          (unsigned)records[0].kind);
    CHECK(records[0].origin == WZ_DISSECT_ORIGIN_STREAM,
          "a TCP flow's messages come from the STREAM list, got %u",
          (unsigned)records[0].origin);
    CHECK(records[0].anchor_space == WZ_DISSECT_ANCHOR_STREAM_BYTES,
          "and their anchor is a byte offset, not a packet index, got %u",
          (unsigned)records[0].anchor_space);
    /* The 2-byte length prefix framed one message of one byte. */
    CHECK(records[0].unit_len == 1, "unit_len=%llu, expected 1",
          (unsigned long long)records[0].unit_len);
    /* A DIFFERENT LIST MUST NOT SHARE A COORDINATE SPACE. This stream's
     * anchors are byte offsets starting at zero and the datagram list's are
     * packet indices starting at zero; a consumer that grouped the two would
     * read two distinct messages as one. `anchor_space` says they are read
     * differently and `list_id` is what says they may not be compared at all. */
    CHECK(records[0].list_id != datagram_list,
          "the stream list took the datagram list's id (%llu)",
          (unsigned long long)datagram_list);

    /* THE ROWS AFTER A CURSOR, from the C side. The handle above holds two
     * messages of two lists. Asking from 0 must hand back rows that carry a
     * sequence number and a window that names the cursor to ask next; asking
     * from that number must hand back no row. Parsed by hand, because this file
     * takes no JSON library and the property is the two keys and the count. */
    {
        char *doc = NULL;
        const char *at;
        unsigned long long through = 0;
        rc = wz_dissect_live_fields_since(h, NULL, 0, "", 0, &doc);
        CHECK(rc == WZ_DISSECT_OK, "fields_since rc=%d", rc);
        CHECK(doc != NULL && strstr(doc, "\"seq\":") != NULL,
              "a live row must carry its sequence number");
        at = doc == NULL ? NULL : strstr(doc, "\"through_seq\":");
        CHECK(at != NULL, "a since document says where to ask next");
        if (at != NULL) {
            at += strlen("\"through_seq\":");
            while (*at >= '0' && *at <= '9') {
                through = through * 10 + (unsigned long long)(*at - '0');
                at++;
            }
        }
        CHECK(through > 0, "through_seq=%llu after rows were issued", through);
        wz_dissect_string_free(doc);
        doc = NULL;
        rc = wz_dissect_live_fields_since(h, NULL, 0, "", through, &doc);
        CHECK(rc == WZ_DISSECT_OK, "fields_since past the last row rc=%d", rc);
        CHECK(doc != NULL && strstr(doc, "\"seq\":") == NULL,
              "nothing is left to number after through_seq");
        wz_dissect_string_free(doc);
        doc = NULL;
        rc = wz_dissect_live_fields_since(NULL, NULL, 0, "", 0, &doc);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null handle since rc=%d", rc);
    }
    wz_dissect_live_close(h);

    /* A CEILING THAT BITES IS COUNTED, through the library's preset rather than a
     * number invented for a test.
     *
     * WZ_DISSECT_LIMITS_LIVE_TAP keeps 10 000 decoded messages per flow, so
     * feeding two more than that and draining afterwards is the whole of the
     * shape: the oldest two are gone, and a reader that only counted what it
     * received would read a FLOOR as a total. This is the assertion that makes
     * wz_dissect_live_lost a measurement rather than a field that is always
     * zero. */
    h = NULL;
    rc = wz_dissect_live_open(WZ_DISSECT_LIMITS_LIVE_TAP, &h);
    CHECK(rc == WZ_DISSECT_OK, "ceiling live_open rc=%d", rc);
    frame_len = udp_keepalive_frame(frame);
    for (i = 0; i < 10002; i++) {
        rc = wz_dissect_live_push(h, 1, (uint64_t)(i + 1) * 1000000u, frame, frame_len);
        CHECK(rc == WZ_DISSECT_OK, "ceiling push %zu rc=%d", i, rc);
    }
    CHECK(wz_dissect_live_lost(h) == 0,
          "nothing is lost until a drain looks: the counter is what the "
          "CONSUMER missed, got %llu", (unsigned long long)wz_dissect_live_lost(h));
    written = 999;
    rc = wz_dissect_live_drain(h, records, 8, &written);
    CHECK(rc == WZ_DISSECT_OK, "ceiling drain rc=%d", rc);
    CHECK(written == 8, "the buffer takes what it holds, got %zu", written);
    CHECK(wz_dissect_live_lost(h) == 2,
          "the ceiling discarded 2 of 10002 and must say so, got %llu",
          (unsigned long long)wz_dissect_live_lost(h));
    /* And the first record handed out is the OLDEST SURVIVOR, not the oldest
     * message: a drain that resumed from a watermark the trim invalidated would
     * be reading the list at the wrong place entirely. */
    CHECK(records[0].anchor == 2, "expected the third packet, got %llu",
          (unsigned long long)records[0].anchor);
    wz_dissect_live_close(h);
    return 0;
}

/* (ABI 38) -- THE SELECTOR'S VERDICT OVER THE ROWS AFTER A CURSOR, driven from C.
 *
 * What only C can say: the cursor is a `uint64_t` this translation unit passes by
 * value and reads back out of a document it owns, the selector crosses as a C
 * string, and the document is released by the consumer's own free. The arms are
 * the ones a consumer keeping a list current goes through: every row from 0, the
 * rows after the cursor and no more, a quiet call, a selector that does not parse,
 * and the caller bugs. The revised rows need an exchange to close, and that is
 * held where records can be built (the Rust tests). */
static unsigned long long since_through(const char *doc) {
    const char *at = strstr(doc, "\"through_seq\":");
    return at ? strtoull(at + strlen("\"through_seq\":"), NULL, 10) : 0;
}

static int check_selection_since_door(void) {
    wz_dissect_live *h = NULL;
    unsigned char frame[64];
    size_t frame_len = udp_keepalive_frame(frame);
    char *doc = NULL;
    unsigned long long cursor;
    int rc;

    rc = wz_dissect_live_open(WZ_DISSECT_LIMITS_NONE, &h);
    CHECK(rc == WZ_DISSECT_OK, "since live_open rc=%d", rc);
    rc = wz_dissect_live_push(h, 1, 1000000u, frame, frame_len);
    CHECK(rc == WZ_DISSECT_OK, "since push rc=%d", rc);
    rc = wz_dissect_live_push(h, 1, 2000000u, frame, frame_len);
    CHECK(rc == WZ_DISSECT_OK, "since second push rc=%d", rc);

    /* From zero: every row, numbered, with the window to ask next. */
    rc = wz_dissect_live_selection_since(h, "bytes >= 0", 0, &doc);
    CHECK(rc == WZ_DISSECT_OK && doc != NULL, "since from 0 rc=%d", rc);
    CHECK(strstr(doc, "\"document\":{\"name\":\"selection_since\",\"revision\":8") !=
              NULL,
          "the since document must open with its name and revision: %s", doc);
    CHECK(strstr(doc, "\"continued\":false") != NULL,
          "the first call under a selector begins its memory: %s", doc);
    CHECK(strstr(doc, "\"seq\":1,") != NULL && strstr(doc, "\"seq\":2,") != NULL,
          "both rows are numbered: %s", doc);
    CHECK(strstr(doc, "\"revised\":[]") != NULL,
          "nothing was said before, so nothing is revised: %s", doc);
    /* Judged since since-document revision 4: a KeepAlive answers a record
     * term such as `bytes` as a field it does not carry. */
    CHECK(strstr(doc, "\"selected\":\"no\"") != NULL &&
              strstr(doc, "\"selected\":\"unjudged\"") == NULL,
          "a KeepAlive's row is judged, and carries no bytes: %s", doc);
    cursor = since_through(doc);
    CHECK(cursor == 2, "through_seq=%llu after two rows", cursor);
    wz_dissect_string_free(doc);
    doc = NULL;

    /* A third row arrives; asked at the cursor, only it is written. */
    rc = wz_dissect_live_push(h, 1, 3000000u, frame, frame_len);
    CHECK(rc == WZ_DISSECT_OK, "since third push rc=%d", rc);
    rc = wz_dissect_live_selection_since(h, "bytes >= 0", cursor, &doc);
    CHECK(rc == WZ_DISSECT_OK && doc != NULL, "since at the cursor rc=%d", rc);
    CHECK(strstr(doc, "\"seq\":3,") != NULL && strstr(doc, "\"seq\":2,") == NULL &&
              strstr(doc, "\"seq\":1,") == NULL,
          "only the row after the cursor is written: %s", doc);
    CHECK(strstr(doc, "\"continued\":true") != NULL,
          "the next call under the same selector finds its memory: %s", doc);
    CHECK(strstr(doc, "\"revised\":[]") != NULL,
          "a KeepAlive's word does not move: %s", doc);
    cursor = since_through(doc);
    CHECK(cursor == 3, "through_seq=%llu after three rows", cursor);
    wz_dissect_string_free(doc);
    doc = NULL;

    /* Quiet: nothing is new and nothing moved. */
    rc = wz_dissect_live_selection_since(h, "bytes >= 0", cursor, &doc);
    CHECK(rc == WZ_DISSECT_OK && doc != NULL, "quiet since rc=%d", rc);
    CHECK(strstr(doc, "\"rows\":[]") != NULL && strstr(doc, "\"revised\":[]") != NULL,
          "a quiet call writes nothing: %s", doc);
    wz_dissect_string_free(doc);
    doc = NULL;

    /* An empty selector is the identity: coordinates and no verdict. */
    rc = wz_dissect_live_selection_since(h, "", 0, &doc);
    CHECK(rc == WZ_DISSECT_OK && doc != NULL, "empty selector since rc=%d", rc);
    CHECK(strstr(doc, "\"selected\"") == NULL,
          "an empty selector asks nothing and says no word: %s", doc);
    wz_dissect_string_free(doc);
    doc = NULL;

    /* A selector that does not parse is a SELECTOR error, and no string. */
    rc = wz_dissect_live_selection_since(h, "kind ==", 0, &doc);
    CHECK(rc == WZ_DISSECT_ERR_SELECTOR && doc == NULL,
          "a bad selector must be ERR_SELECTOR and no string, rc=%d", rc);

    /* Caller bugs. */
    rc = wz_dissect_live_selection_since(NULL, "bytes >= 0", 0, &doc);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null handle rc=%d", rc);
    rc = wz_dissect_live_selection_since(h, NULL, 0, &doc);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null selector rc=%d", rc);
    rc = wz_dissect_live_selection_since(h, "bytes >= 0", 0, NULL);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null out rc=%d", rc);

    /* (ABI 58) -- the two doors that read samples by declarations. KeepAlive
     * rows carry no sample, so the words are the older doors' words; what the
     * declarations decide is held where samples can be built (the Rust tests). */
    {
        char *older = NULL;
        char *declaring = NULL;

        rc = wz_dissect_live_selection(h, "bytes >= 0", &older);
        CHECK(rc == WZ_DISSECT_OK && older != NULL, "selection rc=%d", rc);
        rc = wz_dissect_live_selection_declaring(h, "", "bytes >= 0", &declaring);
        CHECK(rc == WZ_DISSECT_OK && declaring != NULL,
              "selection_declaring rc=%d", rc);
        CHECK(strcmp(older, declaring) == 0,
              "rows that carry no sample read the same words:\n%s\n%s", older,
              declaring);
        wz_dissect_string_free(declaring);
        wz_dissect_string_free(older);
        declaring = NULL;

        /* The same selector under a declaration text is another memory: the
         * one memory the handle keeps was the no-text one, so this call
         * begins its own. */
        rc = wz_dissect_live_selection_since_declaring(h, "", "bytes >= 0", 0,
                                                       &declaring);
        CHECK(rc == WZ_DISSECT_OK && declaring != NULL,
              "selection_since_declaring rc=%d", rc);
        CHECK(strstr(declaring,
                     "\"document\":{\"name\":\"selection_since\",\"revision\":8") !=
                  NULL,
              "the since document under declarations: %s", declaring);
        CHECK(strstr(declaring, "\"continued\":false") != NULL,
              "a declaration text begins a memory of its own: %s", declaring);
        wz_dissect_string_free(declaring);
        declaring = NULL;
        rc = wz_dissect_live_selection_since_declaring(h, "", "bytes >= 0", 0,
                                                       &declaring);
        CHECK(rc == WZ_DISSECT_OK && declaring != NULL &&
                  strstr(declaring, "\"continued\":true") != NULL,
              "the same selector and text find their memory: rc=%d %s", rc,
              declaring ? declaring : "(null)");
        wz_dissect_string_free(declaring);
        declaring = NULL;

        /* Refusals: no string with any of them. */
        rc = wz_dissect_live_selection_declaring(h, "not a declaration",
                                                 "bytes >= 0", &declaring);
        CHECK(rc == WZ_DISSECT_ERR_DECLARATION && declaring == NULL,
              "a refused text is ERR_DECLARATION, rc=%d", rc);
        rc = wz_dissect_live_selection_since_declaring(h, "not a declaration",
                                                       "bytes >= 0", 0, &declaring);
        CHECK(rc == WZ_DISSECT_ERR_DECLARATION && declaring == NULL,
              "a refused text on the since door is ERR_DECLARATION, rc=%d", rc);
        rc = wz_dissect_live_selection_declaring(h, "", "kind ==", &declaring);
        CHECK(rc == WZ_DISSECT_ERR_SELECTOR && declaring == NULL,
              "a bad selector is ERR_SELECTOR, rc=%d", rc);
        rc = wz_dissect_live_selection_since_declaring(h, "", "kind ==", 0,
                                                       &declaring);
        CHECK(rc == WZ_DISSECT_ERR_SELECTOR && declaring == NULL,
              "a bad selector on the since door is ERR_SELECTOR, rc=%d", rc);
        rc = wz_dissect_live_selection_declaring(h, NULL, "bytes >= 0", &declaring);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null declarations rc=%d", rc);
        rc = wz_dissect_live_selection_declaring(NULL, "", "bytes >= 0", &declaring);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null handle rc=%d", rc);
        rc = wz_dissect_live_selection_since_declaring(h, "", NULL, 0, &declaring);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null selector rc=%d", rc);
        rc = wz_dissect_live_selection_since_declaring(h, "", "bytes >= 0", 0, NULL);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null out rc=%d", rc);
    }
    wz_dissect_live_close(h);
    return 0;
}

/* (ABI 45) -- THE SELECTED PACKETS DOOR, driven from C: the summary is the
 * header's 80-byte struct, the count crosses as a size_t the caller owns, and a
 * NULL buffer with capacity 0 asks for the count alone. Three keepalives judged
 * under a record term are three `no` rows and no packet. Which packets a picked
 * row names needs records to pick, and that is held where records can be built
 * (the Rust tests). */
static int check_selected_packets_door(void) {
    wz_dissect_live *h = NULL;
    unsigned char frame[64];
    size_t frame_len = udp_keepalive_frame(frame);
    wz_dissect_selected_packets s;
    size_t needed = 99;
    uint64_t packets[4] = {7, 7, 7, 7};
    int rc;

    CHECK(sizeof(wz_dissect_selected_packets) == 80, "summary size %zu",
          sizeof(wz_dissect_selected_packets));
    CHECK(offsetof(wz_dissect_selected_packets, rows_trimmed) == 32,
          "rows_trimmed offset");
    CHECK(offsetof(wz_dissect_selected_packets, context_unplaced) == 72,
          "context_unplaced offset");

    rc = wz_dissect_live_open(WZ_DISSECT_LIMITS_NONE, &h);
    CHECK(rc == WZ_DISSECT_OK, "selected live_open rc=%d", rc);
    rc = wz_dissect_live_push(h, 1, 1000000u, frame, frame_len);
    CHECK(rc == WZ_DISSECT_OK, "selected push rc=%d", rc);
    rc = wz_dissect_live_push(h, 1, 2000000u, frame, frame_len);
    CHECK(rc == WZ_DISSECT_OK, "selected second push rc=%d", rc);
    rc = wz_dissect_live_push(h, 1, 3000000u, frame, frame_len);
    CHECK(rc == WZ_DISSECT_OK, "selected third push rc=%d", rc);

    rc = wz_dissect_live_selected_packets(h, "bytes >= 0",
                                          WZ_DISSECT_SELECTED_WITH_CONTEXT, NULL, 0,
                                          &needed, &s);
    CHECK(rc == WZ_DISSECT_OK, "selected count rc=%d", rc);
    CHECK(needed == 0 && s.packets == 0, "no row picked, no packet: %zu", needed);
    CHECK(s.rows_no == 3 && s.rows_yes == 0, "three keepalives judged no: %llu",
          (unsigned long long)s.rows_no);
    rc = wz_dissect_live_selected_packets(h, "bytes >= 0",
                                          WZ_DISSECT_SELECTED_ROWS_ONLY, packets, 4,
                                          &needed, &s);
    CHECK(rc == WZ_DISSECT_OK && packets[0] == 7, "nothing written rc=%d", rc);

    /* Refusals leave zeros, never a stale count. */
    needed = 99;
    rc = wz_dissect_live_selected_packets(h, "bytes >= 0", 5, NULL, 0, &needed, &s);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && needed == 0 && s.rows_no == 0,
          "an unknown flags value rc=%d", rc);
    rc = wz_dissect_live_selected_packets(h, "kind ==",
                                          WZ_DISSECT_SELECTED_ROWS_ONLY, NULL, 0,
                                          &needed, &s);
    CHECK(rc == WZ_DISSECT_ERR_SELECTOR, "a bad selector rc=%d", rc);
    rc = wz_dissect_live_selected_packets(h, "bytes >= 0",
                                          WZ_DISSECT_SELECTED_ROWS_ONLY, NULL, 4,
                                          &needed, &s);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "a NULL buffer with capacity rc=%d", rc);
    rc = wz_dissect_live_selected_packets(NULL, "bytes >= 0",
                                          WZ_DISSECT_SELECTED_ROWS_ONLY, NULL, 0,
                                          &needed, &s);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null handle rc=%d", rc);
    wz_dissect_live_close(h);
    return 0;
}

/* (ABI 46) -- THE PACKETS OF ONE LINK TYPE, driven from C: the record is the
 * header's 48-byte struct, and the count and the cut cross as a size_t and an
 * int the caller owns. Bytes that are not a container are refused with zeros.
 * Records with flags need a pcapng to read, and that is built where the writer
 * is (the Rust tests). */
static int check_packets_of_link_type_door(void) {
    /* A whole classic header long, with a magic no container has: shorter
     * input is a header not yet all there, which is `partial` and not this. */
    static const unsigned char not_a_container[32] = {0xde, 0xad, 0xbe, 0xef};
    wz_dissect_raw_packet rows[2];
    size_t needed = 99;
    int partial = 99;
    int rc;

    CHECK(sizeof(wz_dissect_raw_packet) == 48, "record size %zu",
          sizeof(wz_dissect_raw_packet));
    CHECK(offsetof(wz_dissect_raw_packet, len) == 24, "len offset");
    CHECK(offsetof(wz_dissect_raw_packet, flags) == 36, "flags offset");
    CHECK(offsetof(wz_dissect_raw_packet, has_flags) == 40, "has_flags offset");

    rc = wz_dissect_pcap_packets_of_link_type(not_a_container,
                                              sizeof not_a_container, 147, rows, 2,
                                              &needed, &partial);
    CHECK(rc == WZ_DISSECT_ERR_BAD_CAPTURE && needed == 0 && partial == 0,
          "not a container rc=%d", rc);
    rc = wz_dissect_pcap_packets_of_link_type(not_a_container,
                                              sizeof not_a_container, 147, NULL, 2,
                                              &needed, &partial);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "a NULL buffer with capacity rc=%d", rc);
    rc = wz_dissect_pcap_packets_of_link_type(NULL, 0, 147, NULL, 0, &needed,
                                              &partial);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null bytes rc=%d", rc);
    return 0;
}

/* (ABI 47) -- THE CUSTOM OPTIONS OF THE PACKETS OF ONE LINK TYPE, driven from C
 * over containers assembled HERE, byte by byte, from the pcapng layout and not by
 * the library's own writer: a reader and a writer that agree prove only that
 * they share a belief. One section in each byte order, each with a LINKTYPE_USER0
 * (147) interface and one packet of four bytes whose block carries ONE Custom
 * Option: code 2989 (binary, can be copied), organization 0x01020304, twelve
 * bytes of 0xAA. The option's length is 16 because it counts the four bytes of
 * the organization number. */
static const unsigned char custom_option_le[] = {
    /* Section Header: type, length 28, byte-order magic, 1.0, length unknown */
    0x0A, 0x0D, 0x0D, 0x0A, 0x1C, 0x00, 0x00, 0x00, 0x4D, 0x3C, 0x2B, 0x1A,
    0x01, 0x00, 0x00, 0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
    0x1C, 0x00, 0x00, 0x00,
    /* Interface Description: link type 147, snaplen 0, if_tsresol 6, end */
    0x01, 0x00, 0x00, 0x00, 0x20, 0x00, 0x00, 0x00, 0x93, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x09, 0x00, 0x01, 0x00, 0x06, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x20, 0x00, 0x00, 0x00,
    /* Enhanced Packet: length 60, interface 0, time 1, captured 4, original 4 */
    0x06, 0x00, 0x00, 0x00, 0x3C, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00,
    0x04, 0x00, 0x00, 0x00, 0x01, 0x02, 0x03, 0x04,
    /* the option: 2989, length 16, organization, twelve bytes of data, end */
    0xAD, 0x0B, 0x10, 0x00, 0x04, 0x03, 0x02, 0x01, 0xAA, 0xAA, 0xAA, 0xAA,
    0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0x00, 0x00, 0x00, 0x00,
    0x3C, 0x00, 0x00, 0x00,
};

static const unsigned char custom_option_be[] = {
    0x0A, 0x0D, 0x0D, 0x0A, 0x00, 0x00, 0x00, 0x1C, 0x1A, 0x2B, 0x3C, 0x4D,
    0x00, 0x01, 0x00, 0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
    0x00, 0x00, 0x00, 0x1C,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x20, 0x00, 0x93, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x09, 0x00, 0x01, 0x06, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x20,
    0x00, 0x00, 0x00, 0x06, 0x00, 0x00, 0x00, 0x3C, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x04,
    0x00, 0x00, 0x00, 0x04, 0x01, 0x02, 0x03, 0x04,
    0x0B, 0xAD, 0x00, 0x10, 0x01, 0x02, 0x03, 0x04, 0xAA, 0xAA, 0xAA, 0xAA,
    0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x3C,
};

static int check_custom_options_container(const unsigned char *file,
                                         size_t file_len, const char *order,
                                         unsigned char want_big_endian) {
    wz_dissect_custom_option rows[2];
    size_t needed = 99;
    size_t malformed = 99;
    int partial = 99;
    unsigned char twelve[12];
    int rc;

    memset(twelve, 0xAA, sizeof twelve);

    rc = wz_dissect_pcap_custom_options_of_link_type(
        file, file_len, 147, NULL, 0, &needed, &malformed, &partial);
    CHECK(rc == WZ_DISSECT_OK && needed == 1 && malformed == 0 && partial == 0,
          "%s: sizing rc=%d needed=%zu malformed=%zu partial=%d", order, rc, needed,
          malformed, partial);

    rc = wz_dissect_pcap_custom_options_of_link_type(
        file, file_len, 147, rows, 2, &needed, &malformed, &partial);
    CHECK(rc == WZ_DISSECT_OK && needed == 1, "%s: reading rc=%d needed=%zu",
          order, rc, needed);
    CHECK(rows[0].packet == 0 && rows[0].index == 0, "%s: packet %llu index %u",
          order, (unsigned long long)rows[0].packet, (unsigned)rows[0].index);
    CHECK(rows[0].organization == 0x01020304u, "%s: organization 0x%x", order,
          (unsigned)rows[0].organization);
    CHECK(rows[0].code == 2989 && rows[0].copyable == 1 && rows[0].text == 0,
          "%s: code %u copyable %u text %u", order, (unsigned)rows[0].code,
          (unsigned)rows[0].copyable, (unsigned)rows[0].text);
    /* The record says the section's byte order, so a number in the data is read
     * in it and not in a guess; the reserved bytes are zero. */
    CHECK(rows[0].big_endian == want_big_endian, "%s: big_endian %u, expected %u",
          order, (unsigned)rows[0].big_endian, (unsigned)want_big_endian);
    CHECK(rows[0].reserved[0] == 0 && rows[0].reserved[6] == 0,
          "%s: the reserved bytes are not zero", order);
    CHECK(rows[0].len == 12 && rows[0].offset + rows[0].len <= file_len,
          "%s: len %u offset %llu", order, (unsigned)rows[0].len,
          (unsigned long long)rows[0].offset);
    CHECK(memcmp(file + rows[0].offset, twelve, sizeof twelve) == 0,
          "%s: the data is not where the record says", order);

    /* A buffer with no room is not written to, and still says how many. */
    rows[0].packet = 77;
    rc = wz_dissect_pcap_custom_options_of_link_type(
        file, file_len, 147, rows, 0, &needed, &malformed, &partial);
    CHECK(rc == WZ_DISSECT_OK && needed == 1 && rows[0].packet == 77,
          "%s: a buffer with no room was written: rc=%d needed=%zu", order, rc,
          needed);

    /* The control: no packet is on Ethernet, so no option is. */
    rc = wz_dissect_pcap_custom_options_of_link_type(
        file, file_len, 1, NULL, 0, &needed, &malformed, &partial);
    CHECK(rc == WZ_DISSECT_OK && needed == 0, "%s: another link type rc=%d needed=%zu",
          order, rc, needed);

    /* Cut inside the packet's block: the cut is said, and nothing is invented. */
    rc = wz_dissect_pcap_custom_options_of_link_type(
        file, file_len - 2, 147, NULL, 0, &needed, &malformed, &partial);
    CHECK(rc == WZ_DISSECT_OK && needed == 0 && partial == 1,
          "%s: a cut container rc=%d needed=%zu partial=%d", order, rc, needed,
          partial);
    return 0;
}

static int check_custom_options_door(void) {
    /* A whole classic header long, with a magic no container has. */
    static const unsigned char not_a_container[32] = {0xde, 0xad, 0xbe, 0xef};
    wz_dissect_custom_option rows[1];
    size_t needed = 99;
    size_t malformed = 99;
    int partial = 99;
    int rc;

    CHECK(sizeof(wz_dissect_custom_option) == 40, "record size %zu",
          sizeof(wz_dissect_custom_option));
    CHECK(offsetof(wz_dissect_custom_option, offset) == 8, "offset offset");
    CHECK(offsetof(wz_dissect_custom_option, len) == 16, "len offset");
    CHECK(offsetof(wz_dissect_custom_option, organization) == 20,
          "organization offset");
    CHECK(offsetof(wz_dissect_custom_option, index) == 24, "index offset");
    CHECK(offsetof(wz_dissect_custom_option, code) == 28, "code offset");
    CHECK(offsetof(wz_dissect_custom_option, copyable) == 30, "copyable offset");
    CHECK(offsetof(wz_dissect_custom_option, text) == 31, "text offset");
    CHECK(offsetof(wz_dissect_custom_option, big_endian) == 32,
          "big_endian offset");
    CHECK(offsetof(wz_dissect_custom_option, reserved) == 33, "reserved offset");

    if (check_custom_options_container(custom_option_le, sizeof custom_option_le,
                                       "little-endian", 0) != 0) {
        return 1;
    }
    if (check_custom_options_container(custom_option_be, sizeof custom_option_be,
                                       "big-endian", 1) != 0) {
        return 1;
    }

    rc = wz_dissect_pcap_custom_options_of_link_type(
        not_a_container, sizeof not_a_container, 147, rows, 1, &needed, &malformed,
        &partial);
    CHECK(rc == WZ_DISSECT_ERR_BAD_CAPTURE && needed == 0 && malformed == 0 &&
              partial == 0,
          "not a container rc=%d", rc);
    rc = wz_dissect_pcap_custom_options_of_link_type(
        not_a_container, sizeof not_a_container, 147, NULL, 1, &needed, &malformed,
        &partial);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "a NULL buffer with capacity rc=%d", rc);
    rc = wz_dissect_pcap_custom_options_of_link_type(
        NULL, 0, 147, NULL, 0, &needed, &malformed, &partial);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null bytes rc=%d", rc);
    return 0;
}

/* (ABI 49) -- THE LOCAL-USE OPTIONS OF THE PACKETS OF ONE LINK TYPE, driven from
 * C over containers assembled HERE, byte by byte, as above. One section in each
 * byte order, each with a LINKTYPE_USER0 (147) interface and one packet of four
 * bytes whose block carries ONE option with a code for local use: 0x8001, a value
 * of sixteen bytes -- the marker "WZLO", the number 0x01020304 written in the
 * section's own byte order, and eight bytes of 0x0B. */
static const unsigned char local_option_le[] = {
    0x0A, 0x0D, 0x0D, 0x0A, 0x1C, 0x00, 0x00, 0x00, 0x4D, 0x3C, 0x2B, 0x1A,
    0x01, 0x00, 0x00, 0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
    0x1C, 0x00, 0x00, 0x00,
    0x01, 0x00, 0x00, 0x00, 0x20, 0x00, 0x00, 0x00, 0x93, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x09, 0x00, 0x01, 0x00, 0x06, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x20, 0x00, 0x00, 0x00,
    0x06, 0x00, 0x00, 0x00, 0x3C, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00,
    0x04, 0x00, 0x00, 0x00, 0x01, 0x02, 0x03, 0x04,
    /* the option: 0x8001, length 16, "WZLO", the number, eight bytes, end */
    0x01, 0x80, 0x10, 0x00, 0x57, 0x5A, 0x4C, 0x4F, 0x04, 0x03, 0x02, 0x01,
    0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x00, 0x00, 0x00, 0x00,
    0x3C, 0x00, 0x00, 0x00,
};

static const unsigned char local_option_be[] = {
    0x0A, 0x0D, 0x0D, 0x0A, 0x00, 0x00, 0x00, 0x1C, 0x1A, 0x2B, 0x3C, 0x4D,
    0x00, 0x01, 0x00, 0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
    0x00, 0x00, 0x00, 0x1C,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x20, 0x00, 0x93, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x09, 0x00, 0x01, 0x06, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x20,
    0x00, 0x00, 0x00, 0x06, 0x00, 0x00, 0x00, 0x3C, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x04,
    0x00, 0x00, 0x00, 0x04, 0x01, 0x02, 0x03, 0x04,
    0x80, 0x01, 0x00, 0x10, 0x57, 0x5A, 0x4C, 0x4F, 0x01, 0x02, 0x03, 0x04,
    0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x3C,
};

static int check_local_options_container(const unsigned char *file,
                                        size_t file_len, const char *order,
                                        unsigned char want_big_endian) {
    wz_dissect_local_option rows[2];
    size_t needed = 99;
    size_t malformed = 99;
    int partial = 99;
    const unsigned char *value;
    unsigned long number;
    int rc;

    rc = wz_dissect_pcap_local_options_of_link_type(
        file, file_len, 147, NULL, 0, &needed, &malformed, &partial);
    CHECK(rc == WZ_DISSECT_OK && needed == 1 && malformed == 0 && partial == 0,
          "%s: sizing rc=%d needed=%zu malformed=%zu partial=%d", order, rc, needed,
          malformed, partial);

    rc = wz_dissect_pcap_local_options_of_link_type(
        file, file_len, 147, rows, 2, &needed, &malformed, &partial);
    CHECK(rc == WZ_DISSECT_OK && needed == 1, "%s: reading rc=%d needed=%zu",
          order, rc, needed);
    CHECK(rows[0].packet == 0 && rows[0].index == 0, "%s: packet %llu index %u",
          order, (unsigned long long)rows[0].packet, (unsigned)rows[0].index);
    CHECK(rows[0].code == 0x8001, "%s: code 0x%x", order, (unsigned)rows[0].code);
    CHECK(rows[0].len == 16 && rows[0].offset + rows[0].len <= file_len,
          "%s: len %u offset %llu", order, (unsigned)rows[0].len,
          (unsigned long long)rows[0].offset);
    CHECK(rows[0].big_endian == want_big_endian, "%s: big_endian %u, expected %u",
          order, (unsigned)rows[0].big_endian, (unsigned)want_big_endian);
    CHECK(rows[0].reserved[0] == 0 && rows[0].reserved[4] == 0,
          "%s: the reserved bytes are not zero", order);

    /* The value is where the record says, and the number in it is read in the
     * order the record gives: the consumer's whole use of big_endian. */
    value = file + rows[0].offset;
    CHECK(memcmp(value, "WZLO", 4) == 0, "%s: the marker is not where the record says",
          order);
    if (rows[0].big_endian) {
        number = ((unsigned long)value[4] << 24) | ((unsigned long)value[5] << 16) |
                 ((unsigned long)value[6] << 8) | (unsigned long)value[7];
    } else {
        number = ((unsigned long)value[7] << 24) | ((unsigned long)value[6] << 16) |
                 ((unsigned long)value[5] << 8) | (unsigned long)value[4];
    }
    CHECK(number == 0x01020304ul, "%s: the number reads 0x%lx", order, number);

    /* A buffer with no room is not written to, and still says how many. */
    rows[0].packet = 77;
    rc = wz_dissect_pcap_local_options_of_link_type(
        file, file_len, 147, rows, 0, &needed, &malformed, &partial);
    CHECK(rc == WZ_DISSECT_OK && needed == 1 && rows[0].packet == 77,
          "%s: a buffer with no room was written: rc=%d needed=%zu", order, rc,
          needed);

    /* The control: no packet is on Ethernet, so no option is. */
    rc = wz_dissect_pcap_local_options_of_link_type(
        file, file_len, 1, NULL, 0, &needed, &malformed, &partial);
    CHECK(rc == WZ_DISSECT_OK && needed == 0, "%s: another link type rc=%d needed=%zu",
          order, rc, needed);

    /* Cut inside the packet's block: the cut is said, and nothing is invented. */
    rc = wz_dissect_pcap_local_options_of_link_type(
        file, file_len - 2, 147, NULL, 0, &needed, &malformed, &partial);
    CHECK(rc == WZ_DISSECT_OK && needed == 0 && partial == 1,
          "%s: a cut container rc=%d needed=%zu partial=%d", order, rc, needed,
          partial);

    /* The Custom Option door does not return it: its set is the four codes. */
    rc = wz_dissect_pcap_custom_options_of_link_type(
        file, file_len, 147, NULL, 0, &needed, &malformed, &partial);
    CHECK(rc == WZ_DISSECT_OK && needed == 0,
          "%s: the custom door returned a local option, needed=%zu", order, needed);
    return 0;
}

static int check_local_options_door(void) {
    static const unsigned char not_a_container[32] = {0xde, 0xad, 0xbe, 0xef};
    wz_dissect_local_option rows[1];
    size_t needed = 99;
    size_t malformed = 99;
    int partial = 99;
    int rc;

    CHECK(sizeof(wz_dissect_local_option) == 32, "record size %zu",
          sizeof(wz_dissect_local_option));
    CHECK(offsetof(wz_dissect_local_option, offset) == 8, "offset offset");
    CHECK(offsetof(wz_dissect_local_option, len) == 16, "len offset");
    CHECK(offsetof(wz_dissect_local_option, index) == 20, "index offset");
    CHECK(offsetof(wz_dissect_local_option, code) == 24, "code offset");
    CHECK(offsetof(wz_dissect_local_option, big_endian) == 26, "big_endian offset");
    CHECK(offsetof(wz_dissect_local_option, reserved) == 27, "reserved offset");

    if (check_local_options_container(local_option_le, sizeof local_option_le,
                                      "little-endian", 0) != 0) {
        return 1;
    }
    if (check_local_options_container(local_option_be, sizeof local_option_be,
                                      "big-endian", 1) != 0) {
        return 1;
    }

    rc = wz_dissect_pcap_local_options_of_link_type(
        not_a_container, sizeof not_a_container, 147, rows, 1, &needed, &malformed,
        &partial);
    CHECK(rc == WZ_DISSECT_ERR_BAD_CAPTURE && needed == 0 && malformed == 0 &&
              partial == 0,
          "not a container rc=%d", rc);
    rc = wz_dissect_pcap_local_options_of_link_type(
        not_a_container, sizeof not_a_container, 147, NULL, 1, &needed, &malformed,
        &partial);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "a NULL buffer with capacity rc=%d", rc);
    rc = wz_dissect_pcap_local_options_of_link_type(
        NULL, 0, 147, NULL, 0, &needed, &malformed, &partial);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null bytes rc=%d", rc);
    return 0;
}

/* (ABI 43) -- THE BOUNDED OPEN, driven from C: the two ceilings on decoded
 * messages are the caller's. Twelve keepalives on ONE flow under a per-flow
 * ceiling of 4 and a total of 5 leave four held (the per-flow ceiling is the
 * stricter), eight taken, and the retention document names both figures; a null
 * `out` is refused. */
static int check_open_bounded_door(void) {
    wz_dissect_live *h = NULL;
    unsigned char frame[64];
    size_t frame_len = udp_keepalive_frame(frame);
    char *doc = NULL;
    unsigned i;
    int rc;

    rc = wz_dissect_live_open_bounded(4, 5, NULL);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null out rc=%d", rc);

    rc = wz_dissect_live_open_bounded(4, 5, &h);
    CHECK(rc == WZ_DISSECT_OK && h != NULL, "open_bounded rc=%d", rc);
    for (i = 0; i < 12; i++) {
        rc = wz_dissect_live_push(h, 1, 1000000u + i, frame, frame_len);
        CHECK(rc == WZ_DISSECT_OK, "bounded push %u rc=%d", i, rc);
    }
    rc = wz_dissect_live_retention(h, &doc);
    CHECK(rc == WZ_DISSECT_OK && doc != NULL, "bounded retention rc=%d", rc);
    CHECK(strstr(doc, "\"frames_per_flow\":4,\"frames_total\":5,") != NULL,
          "both ceilings are named beside what is held: %s", doc);
    CHECK(strstr(doc, "\"held\":{\"frames\":4,") != NULL,
          "four messages are held under the per-flow ceiling: %s", doc);
    wz_dissect_string_free(doc);
    wz_dissect_live_close(h);
    return 0;
}

/* Defined below with the replay door's check, which it was written for; the
 * container doors' checks above that definition build their files with it
 * too. */
static size_t pcap_of_frames(unsigned char *out, const unsigned char *frame,
                             size_t frame_len, size_t n);

/* (ABI 61) -- THE OPTIONS DOOR, driven from C: a sized struct the caller owns,
 * zeroed and given its own size. It refuses a NULL struct, a size below the
 * first published one and a link-type count with no list; and a declared link
 * type is read as a serial line where the same packet on an undeclared handle
 * is skipped. The packet is not a valid serial frame, which the declaration
 * does not need: what moves is whether the link type is read at all. */
static int check_open_with_door(void) {
    static const unsigned char not_a_frame[] = {0x11, 0x22, 0x33};
    static const unsigned int serial[] = {147};
    wz_dissect_live_options o;
    wz_dissect_live *h = NULL;
    char *doc = NULL;
    int rc;

    if (sizeof(void *) == 8) {
        CHECK(sizeof(wz_dissect_live_options) >= 40,
              "the options are %zu bytes", sizeof(wz_dissect_live_options));
        CHECK(offsetof(wz_dissect_live_options, limits) == 8, "limits offset");
        CHECK(offsetof(wz_dissect_live_options, serial_link_type_count) == 12,
              "serial_link_type_count offset");
        CHECK(offsetof(wz_dissect_live_options, serial_link_types) == 16,
              "serial_link_types offset");
        CHECK(offsetof(wz_dissect_live_options, frames_per_flow) == 24,
              "frames_per_flow offset");
        CHECK(offsetof(wz_dissect_live_options, frames_total) == 32,
              "frames_total offset");
        CHECK(offsetof(wz_dissect_live_options, stream_bytes_per_direction) == 40,
              "stream_bytes_per_direction offset");
        CHECK(offsetof(wz_dissect_live_options, reassembly_window_ms) == 48,
              "reassembly_window_ms offset");
        CHECK(offsetof(wz_dissect_live_options, chain_bytes) == 56,
              "chain_bytes offset");
        CHECK(offsetof(wz_dissect_live_options, stream_bytes_total) == 64,
              "stream_bytes_total offset");
        CHECK(sizeof(wz_dissect_live_options) == 72,
              "the options are %zu bytes, expected 72",
              sizeof(wz_dissect_live_options));
    }

    rc = wz_dissect_live_open_with(NULL, &h);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null options rc=%d", rc);

    memset(&o, 0, sizeof o);
    rc = wz_dissect_live_open_with(&o, &h);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "a size of zero rc=%d", rc);

    o.size = sizeof o;
    o.limits = WZ_DISSECT_LIMITS_NONE;
    o.serial_link_type_count = 1;
    rc = wz_dissect_live_open_with(&o, &h);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "a count with no list rc=%d", rc);

    o.serial_link_types = serial;
    rc = wz_dissect_live_open_with(&o, &h);
    CHECK(rc == WZ_DISSECT_OK && h != NULL, "open_with rc=%d", rc);
    rc = wz_dissect_live_push(h, 147, 1000000u, not_a_frame, sizeof not_a_frame);
    CHECK(rc == WZ_DISSECT_OK, "declared push rc=%d", rc);
    rc = wz_dissect_live_health(h, &doc);
    CHECK(rc == WZ_DISSECT_OK && doc != NULL, "declared health rc=%d", rc);
    CHECK(strstr(doc, "\"link_type\":147") == NULL,
          "a declared link type is read, not skipped: %s", doc);
    wz_dissect_string_free(doc);
    doc = NULL;
    rc = wz_dissect_live_session_table(h, &doc);
    CHECK(rc == WZ_DISSECT_OK && doc != NULL, "declared table rc=%d", rc);
    CHECK(strstr(doc, "\"link\":\"serial\"") != NULL,
          "the declared line is a flow of the table: %s", doc);
    CHECK(strstr(doc, "\"direction_basis\":\"unknown\"") != NULL,
          "one interface cannot separate the wires: %s", doc);
    wz_dissect_string_free(doc);
    doc = NULL;
    wz_dissect_live_close(h);
    h = NULL;

    /* (ABI 62) The byte ceiling is the caller's, and the document that names
     * the ceilings echoes it. */
    memset(&o, 0, sizeof o);
    o.size = sizeof o;
    o.limits = WZ_DISSECT_LIMITS_LIVE_TAP;
    o.stream_bytes_per_direction = 3;
    rc = wz_dissect_live_open_with(&o, &h);
    CHECK(rc == WZ_DISSECT_OK && h != NULL, "byte ceiling open rc=%d", rc);
    rc = wz_dissect_live_retention(h, &doc);
    CHECK(rc == WZ_DISSECT_OK && doc != NULL, "byte ceiling retention rc=%d", rc);
    CHECK(strstr(doc, "\"stream_bytes_per_direction\":3,") != NULL,
          "the caller's byte ceiling is the one named: %s", doc);
    wz_dissect_string_free(doc);
    doc = NULL;
    wz_dissect_live_close(h);
    h = NULL;

    rc = wz_dissect_live_open(WZ_DISSECT_LIMITS_NONE, &h);
    CHECK(rc == WZ_DISSECT_OK && h != NULL, "undeclared open rc=%d", rc);
    rc = wz_dissect_live_push(h, 147, 1000000u, not_a_frame, sizeof not_a_frame);
    CHECK(rc == WZ_DISSECT_OK, "undeclared push rc=%d", rc);
    rc = wz_dissect_live_health(h, &doc);
    CHECK(rc == WZ_DISSECT_OK && doc != NULL, "undeclared health rc=%d", rc);
    CHECK(strstr(doc, "\"interface\":0,\"link_type\":147,\"packets\":1") != NULL,
          "an undeclared link type is skipped and counted: %s", doc);
    wz_dissect_string_free(doc);
    wz_dissect_live_close(h);
    return 0;
}

/* (ABI 63) -- ONE CAPTURE AS TWO CONTAINERS, driven from C: a handle that
 * read the first goes on into the second, numbers its packets on from the
 * first's, hands out the messages of both, and is lent no container after it
 * moved. */
static int check_follow_next_door(void) {
    unsigned char frame[64];
    unsigned char first[24 + 3 * (16 + 64)];
    unsigned char second[24 + 2 * (16 + 64)];
    wz_dissect_record buf[16];
    wz_dissect_live *h = NULL;
    size_t frame_len = udp_keepalive_frame(frame);
    size_t first_len = pcap_of_frames(first, frame, frame_len, 3);
    size_t second_len = pcap_of_frames(second, frame, frame_len, 2);
    uint64_t first_packet = 0;
    uint64_t oldest = 0;
    uint64_t current = 0;
    size_t n = 0;
    int rc;

    rc = wz_dissect_live_open(WZ_DISSECT_LIMITS_NONE, &h);
    CHECK(rc == WZ_DISSECT_OK && h != NULL, "follow_next open rc=%d", rc);
    rc = wz_dissect_live_follow_next(h, second, second_len, NULL);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null first_packet rc=%d", rc);
    rc = wz_dissect_live_follow(h, first, first_len);
    CHECK(rc == WZ_DISSECT_OK, "first container rc=%d", rc);
    rc = wz_dissect_live_follow_next(h, second, second_len, &first_packet);
    CHECK(rc == WZ_DISSECT_OK, "next container rc=%d", rc);
    CHECK(first_packet == 3, "the next container begins at packet %llu, not 3",
          (unsigned long long)first_packet);
    rc = wz_dissect_live_drain(h, buf, 16, &n);
    CHECK(rc == WZ_DISSECT_OK && n == 5, "five keep-alives, drained %zu", n);
    CHECK(buf[3].anchor == 3 && buf[4].anchor == 4,
          "the second container's packets are numbered on: %llu %llu",
          (unsigned long long)buf[3].anchor, (unsigned long long)buf[4].anchor);
    rc = wz_dissect_live_follow_lent(h, second, second_len);
    CHECK(rc == WZ_DISSECT_OK, "a moved handle is lent rc=%d", rc);
    rc = wz_dissect_live_oldest_container(h, &oldest, &current);
    CHECK(rc == WZ_DISSECT_OK && oldest == 1 && current == 1,
          "a handle that copied reads no container: rc=%d %llu %llu", rc,
          (unsigned long long)oldest, (unsigned long long)current);
    wz_dissect_live_close(h);

    /* (ABI 66) -- the same capture lent as two containers: the handle goes on
     * reading the first for the datagrams it keeps there. */
    h = NULL;
    rc = wz_dissect_live_open(WZ_DISSECT_LIMITS_NONE, &h);
    CHECK(rc == WZ_DISSECT_OK && h != NULL, "lent open rc=%d", rc);
    rc = wz_dissect_live_follow_lent(h, first, first_len);
    CHECK(rc == WZ_DISSECT_OK, "first lent container rc=%d", rc);
    rc = wz_dissect_live_follow_next_lent(h, second, second_len, &first_packet);
    CHECK(rc == WZ_DISSECT_OK && first_packet == 3,
          "next lent container rc=%d first=%llu", rc,
          (unsigned long long)first_packet);
    rc = wz_dissect_live_drain(h, buf, 16, &n);
    CHECK(rc == WZ_DISSECT_OK && n == 5, "five lent keep-alives, drained %zu", n);
    rc = wz_dissect_live_oldest_container(h, &oldest, &current);
    CHECK(rc == WZ_DISSECT_OK && oldest == 0 && current == 1,
          "the first lent container is still read: rc=%d %llu %llu", rc,
          (unsigned long long)oldest, (unsigned long long)current);
    rc = wz_dissect_live_oldest_container(h, NULL, &current);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null oldest rc=%d", rc);

    /* (ABI 68) -- the tool deleted the first container: the handle lets go of
     * its three keep-alives and reads only the second. */
    {
        uint64_t released = 99;
        rc = wz_dissect_live_release_containers(h, 2, &released);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && released == 99,
              "the container followed now is refused: rc=%d", rc);
        rc = wz_dissect_live_release_containers(h, 1, NULL);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null released rc=%d", rc);
        rc = wz_dissect_live_release_containers(h, 1, &released);
        CHECK(rc == WZ_DISSECT_OK && released == 3,
              "the first container's keep-alives go: rc=%d released=%llu", rc,
              (unsigned long long)released);
        rc = wz_dissect_live_oldest_container(h, &oldest, &current);
        CHECK(rc == WZ_DISSECT_OK && oldest == 1 && current == 1,
              "the first container is read no more: rc=%d %llu %llu", rc,
              (unsigned long long)oldest, (unsigned long long)current);
        rc = wz_dissect_live_release_containers(h, 1, &released);
        CHECK(rc == WZ_DISSECT_OK && released == 0,
              "a second release takes nothing: rc=%d released=%llu", rc,
              (unsigned long long)released);
        CHECK(wz_dissect_live_lost(h) == 0, "a release is not a loss");
    }
    wz_dissect_live_close(h);
    return 0;
}

/* R2205 (open-debt item 560) -- THE BYTES UNDER THE DESCRIPTION, driven from C.
 *
 * Its own function and not another arm of check_live_door for the reason that
 * one is split out of main: this is a capability, not one more call. What only
 * C can say here is the part that matters to a linking consumer -- the bytes
 * land in an array THIS translation unit declared, at the length this library
 * reported, with nothing to give back afterwards. A Rust test asserting on a
 * `&[u8]` cannot make that statement.
 *
 * The three arms are the three answers, and a test with fewer would pass
 * against a library that returned one of them always:
 *
 *   1. a STREAM record, whose bytes only this reader can produce;
 *   2. a DATAGRAM record, refused BY NAME because the caller is holding the
 *      packet already -- the half of item 560 the consumer cut off itself;
 *   3. a record this handle never issued, refused as a MISS rather than
 *      answered with whatever sits at those coordinates.
 */
static int check_message_bytes_door(void) {
    wz_dissect_live *h = NULL;
    wz_dissect_live *other = NULL;
    unsigned char frame[64];
    unsigned char buf[8];
    size_t frame_len;
    wz_dissect_record records[8];
    wz_dissect_record stream_rec;
    size_t written = 999;
    size_t needed = 999;
    int rc;

    rc = wz_dissect_live_open(WZ_DISSECT_LIMITS_NONE, &h);
    CHECK(rc == WZ_DISSECT_OK, "bytes live_open rc=%d", rc);

    /* 1 -- A STREAM MESSAGE. Its anchor is a byte offset into a stream this
     * reader reassembled, so no packet the caller pushed contains it at that
     * coordinate: this is the arm with no workaround on the consumer's side. */
    frame_len = tcp_keepalive_frame(frame, 1000);
    rc = wz_dissect_live_push(h, 1 /* ETHERNET */, 1000000u, frame, frame_len);
    CHECK(rc == WZ_DISSECT_OK, "stream push rc=%d", rc);
    rc = wz_dissect_live_drain(h, records, 8, &written);
    CHECK(rc == WZ_DISSECT_OK, "stream drain rc=%d", rc);
    CHECK(written == 1, "one framed KeepAlive is one record, got %zu", written);
    CHECK(records[0].anchor_space == WZ_DISSECT_ANCHOR_STREAM_BYTES,
          "this arm is about the stream space, got %u",
          (unsigned)records[0].anchor_space);
    stream_rec = records[0];

    /* SIZE FIRST. A null `out` with a zero `cap` is the documented way to ask
     * for the length alone, and it must not be an argument error. */
    needed = 999;
    rc = wz_dissect_live_message_bytes(h, &stream_rec, NULL, 0, &needed);
    CHECK(rc == WZ_DISSECT_OK, "sizing call rc=%d", rc);
    CHECK(needed == 1, "one KeepAlive is one byte, got %zu", needed);

    /* A SHORT BUFFER WRITES NOTHING. The sentinel is what says so: a door that
     * truncated would leave a prefix here, and a consumer that trusted `needed`
     * would render a fragment as the message. */
    memset(buf, 0xAB, sizeof buf);
    needed = 999;
    rc = wz_dissect_live_message_bytes(h, &stream_rec, buf, 0, &needed);
    CHECK(rc == WZ_DISSECT_OK, "short-buffer rc=%d", rc);
    CHECK(needed == 1, "the length is reported whatever the cap, got %zu", needed);
    CHECK(buf[0] == 0xAB, "a cap below the length must write NOTHING");

    /* AND THEN THE BYTES, into an array this translation unit owns. */
    memset(buf, 0xAB, sizeof buf);
    needed = 999;
    rc = wz_dissect_live_message_bytes(h, &stream_rec, buf, sizeof buf, &needed);
    CHECK(rc == WZ_DISSECT_OK, "byte call rc=%d", rc);
    CHECK(needed == 1, "needed=%zu", needed);
    CHECK(buf[0] == 0x04, "the KeepAlive's own byte, got 0x%02X", buf[0]);
    CHECK(buf[1] == 0xAB, "nothing past the message may be written");

    /* 2 -- A DATAGRAM MESSAGE is refused BY NAME. The caller pushed the packet
     * that carried it and `unit_offset` says where inside it the message is, so
     * copying the bytes back would be handing over what the caller is holding.
     * A `needed` of zero beside the refusal: there is nothing to size for. */
    frame_len = udp_keepalive_frame(frame);
    rc = wz_dissect_live_push(h, 1, 2000000u, frame, frame_len);
    CHECK(rc == WZ_DISSECT_OK, "datagram push rc=%d", rc);
    rc = wz_dissect_live_drain(h, records, 8, &written);
    CHECK(rc == WZ_DISSECT_OK, "datagram drain rc=%d", rc);
    CHECK(written == 1, "expected one datagram record, got %zu", written);
    CHECK(records[0].anchor_space == WZ_DISSECT_ANCHOR_PACKET,
          "this arm is about the packet space, got %u",
          (unsigned)records[0].anchor_space);
    needed = 999;
    rc = wz_dissect_live_message_bytes(h, &records[0], buf, sizeof buf, &needed);
    CHECK(rc == WZ_DISSECT_ERR_NO_BYTE_SOURCE,
          "a packet-anchored record must be refused by NAME, rc=%d", rc);
    CHECK(needed == 0, "a refusal must not report a length to size for: %zu",
          needed);

    /* 3 -- A RECORD FROM ANOTHER HANDLE. Its ids are that handle's, and the
     * failure this rules out is the one that costs data rather than time: a
     * lookup that fell through to some list of THIS handle would hand back
     * another message's bytes with no error anywhere. */
    rc = wz_dissect_live_open(WZ_DISSECT_LIMITS_NONE, &other);
    CHECK(rc == WZ_DISSECT_OK, "second live_open rc=%d", rc);
    needed = 999;
    rc = wz_dissect_live_message_bytes(other, &stream_rec, buf, sizeof buf, &needed);
    CHECK(rc == WZ_DISSECT_ERR_BYTES_RETIRED,
          "a foreign record must MISS, not resolve, rc=%d", rc);
    CHECK(needed == 0, "a miss reports no length, got %zu", needed);
    wz_dissect_live_close(other);

    /* Nulls are refused before anything is dereferenced. */
    rc = wz_dissect_live_message_bytes(NULL, &stream_rec, buf, sizeof buf, &needed);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null handle rc=%d", rc);
    rc = wz_dissect_live_message_bytes(h, NULL, buf, sizeof buf, &needed);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null record rc=%d", rc);
    rc = wz_dissect_live_message_bytes(h, &stream_rec, buf, sizeof buf, NULL);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null needed rc=%d", rc);
    rc = wz_dissect_live_message_bytes(h, &stream_rec, NULL, sizeof buf, &needed);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG,
          "a null buffer with a non-zero cap is a caller bug, rc=%d", rc);

    /* (ABI 19) -- THE JOINED-BUFFER DOOR, on the refusals a C caller
     * branches on. A KeepAlive completed no fragment chain, so it has no joined
     * buffer: refused PER RECORD, with nothing to size for. The positive arm --
     * a completing Fragment answering the record that was split -- is driven in
     * the crate's Rust tests over a capture this file has no builder for. */
    needed = 999;
    rc = wz_dissect_live_reassembled_bytes(h, &stream_rec, buf, sizeof buf, &needed);
    CHECK(rc == WZ_DISSECT_ERR_NOT_REASSEMBLED,
          "a record that completed no chain has no join, rc=%d", rc);
    CHECK(needed == 0, "a refusal must not report a length: %zu", needed);
    CHECK(WZ_DISSECT_ERR_NOT_REASSEMBLED != WZ_DISSECT_ERR_NO_BYTE_SOURCE &&
              WZ_DISSECT_ERR_NOT_REASSEMBLED != WZ_DISSECT_ERR_BYTES_RETIRED,
          "per-record, per-list and positional refusals are three codes");
    rc = wz_dissect_live_reassembled_bytes(NULL, &stream_rec, buf, sizeof buf, &needed);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null handle rc=%d", rc);
    rc = wz_dissect_live_reassembled_bytes(h, NULL, buf, sizeof buf, &needed);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null record rc=%d", rc);
    rc = wz_dissect_live_reassembled_bytes(h, &stream_rec, buf, sizeof buf, NULL);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null needed rc=%d", rc);
    rc = wz_dissect_live_reassembled_bytes(h, &stream_rec, NULL, sizeof buf, &needed);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG,
          "a null buffer with a non-zero cap is a caller bug, rc=%d", rc);
    wz_dissect_live_close(h);

    /* A BATCH, which is where the contract about the slice's END is visible at
     * all. One length prefix declares two messages; the FIRST message's slice
     * runs to the end of the unit and therefore covers both, and the SECOND
     * runs to the end alone. That is not an accident of the implementation --
     * it is the slice the field walker itself was handed, which is what makes a
     * message-relative span out of the `fields` document index it directly. */
    h = NULL;
    rc = wz_dissect_live_open(WZ_DISSECT_LIMITS_NONE, &h);
    CHECK(rc == WZ_DISSECT_OK, "batch live_open rc=%d", rc);
    frame_len = tcp_batch_frame(frame, 2000);
    rc = wz_dissect_live_push(h, 1, 3000000u, frame, frame_len);
    CHECK(rc == WZ_DISSECT_OK, "batch push rc=%d", rc);
    rc = wz_dissect_live_drain(h, records, 8, &written);
    CHECK(rc == WZ_DISSECT_OK, "batch drain rc=%d", rc);
    CHECK(written == 2, "one unit of two KeepAlives is two records, got %zu",
          written);
    CHECK(records[0].anchor == records[1].anchor,
          "two messages of ONE unit share its anchor");
    CHECK(records[0].unit_offset == 0 && records[1].unit_offset == 1,
          "and are told apart by where they stand in it: %u / %u",
          (unsigned)records[0].unit_offset, (unsigned)records[1].unit_offset);

    /* A NON-EMPTY buffer that is still too small. This is the case a zero cap
     * cannot reach: a door that truncated would leave a one-byte prefix here
     * and report a length of two, and a consumer trusting `needed` would render
     * one byte of stale memory as the second. The batch is the only message in
     * this file long enough for the case to exist at all. */
    memset(buf, 0xAB, sizeof buf);
    needed = 999;
    rc = wz_dissect_live_message_bytes(h, &records[0], buf, 1, &needed);
    CHECK(rc == WZ_DISSECT_OK, "batch short-buffer rc=%d", rc);
    CHECK(needed == 2, "the full length is reported whatever the cap: %zu",
          needed);
    CHECK(buf[0] == 0xAB,
          "a cap between zero and the length must still write NOTHING");

    memset(buf, 0xAB, sizeof buf);
    needed = 999;
    rc = wz_dissect_live_message_bytes(h, &records[0], buf, sizeof buf, &needed);
    CHECK(rc == WZ_DISSECT_OK, "batch[0] rc=%d", rc);
    CHECK(needed == 2, "the first message's slice runs to the unit's end: %zu",
          needed);
    CHECK(buf[0] == 0x04 && buf[1] == 0x04, "both KeepAlives, got %02X %02X",
          buf[0], buf[1]);
    CHECK(buf[2] == 0xAB, "and nothing past the unit");

    memset(buf, 0xAB, sizeof buf);
    needed = 999;
    rc = wz_dissect_live_message_bytes(h, &records[1], buf, sizeof buf, &needed);
    CHECK(rc == WZ_DISSECT_OK, "batch[1] rc=%d", rc);
    CHECK(needed == 1, "the second message's slice is what is left: %zu", needed);
    CHECK(buf[0] == 0x04, "the second KeepAlive, got 0x%02X", buf[0]);
    CHECK(buf[1] == 0xAB, "and nothing past it");
    wz_dissect_live_close(h);
    return 0;
}

/* R2171 -- a classic pcap holding `n` copies of `frame`, laid out by hand in
 * the same 24 + 16 form the summary fixture in main uses, little-endian
 * throughout because the magic is written that way.
 *
 * Packet `i` is stamped `(i + 1)` MILLISECONDS, which is what makes the file
 * comparable with the live arm: a live push of the same frames at the same
 * instants must produce the same records, and a fixture whose clock did not
 * line up would leave that comparison untestable. Returns the file length. */
static size_t pcap_of_frames(unsigned char *out, const unsigned char *frame,
                             size_t frame_len, size_t n) {
    static const unsigned char head[24] = {
        0xD4, 0xC3, 0xB2, 0xA1, 0x02, 0x00, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x04, 0x00, 0x01, 0x00, 0x00, 0x00};
    size_t at = sizeof head;
    size_t i;
    memcpy(out, head, sizeof head);
    for (i = 0; i < n; i++) {
        unsigned long usec = (unsigned long)(i + 1) * 1000u;
        memset(out + at, 0, 4); /* ts_sec */
        out[at + 4] = (unsigned char)(usec & 0xFF);
        out[at + 5] = (unsigned char)((usec >> 8) & 0xFF);
        out[at + 6] = (unsigned char)((usec >> 16) & 0xFF);
        out[at + 7] = (unsigned char)((usec >> 24) & 0xFF);
        out[at + 8] = (unsigned char)(frame_len & 0xFF);
        out[at + 9] = (unsigned char)((frame_len >> 8) & 0xFF);
        out[at + 10] = 0;
        out[at + 11] = 0;
        out[at + 12] = out[at + 8]; /* origlen == caplen: nothing was snapped */
        out[at + 13] = out[at + 9];
        out[at + 14] = 0;
        out[at + 15] = 0;
        memcpy(out + at + 16, frame, frame_len);
        at += 16 + frame_len;
    }
    return at;
}

/* R2171 (open-debt item 547) -- THE DOOR BETWEEN THE TWO HALVES, driven from C.
 *
 * Every pcap door in this header takes a whole capture and hands back a JSON
 * document; the live family takes packets one at a time and hands back binary
 * records. Nothing joined them, so a FROZEN capture -- the one input a
 * regression test can hold still -- could not reach the record door at all.
 *
 * What this asserts is not that the symbol exists. It is that the file arm and
 * the live arm answer THE SAME RECORDS for the same frames at the same
 * instants, which is the whole claim: a replay that read the container its own
 * way would be a second reader of the same bytes, and the two would drift. */
static int check_replay_door(void) {
    wz_dissect_live *h = NULL;
    wz_dissect_live *live = NULL;
    unsigned char frame[64];
    unsigned char file[24 + 3 * (16 + 64)];
    unsigned char truncated[8] = {0x0A, 0x0D, 0x0D, 0x0A, 0, 0, 0, 0};
    wz_dissect_record from_file[8];
    wz_dissect_record from_live[8];
    size_t frame_len;
    size_t file_len;
    size_t written = 999;
    size_t i;
    int rc;

    frame_len = udp_keepalive_frame(frame);
    file_len = pcap_of_frames(file, frame, frame_len, 3);

    /* An unknown preset is REFUSED here for the same reason it is at
     * wz_dissect_live_open: the handle this hands back is the same handle, and
     * a caller that believes it asked for a ceiling must not be given none. */
    rc = wz_dissect_pcap_replay(file, file_len, 9, &h);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "unknown preset rc=%d", rc);
    CHECK(h == NULL, "a refused replay handed back a handle");

    rc = wz_dissect_pcap_replay(file, file_len, WZ_DISSECT_LIMITS_NONE, &h);
    CHECK(rc == WZ_DISSECT_OK, "pcap_replay rc=%d", rc);
    CHECK(h != NULL, "OK came back with no handle");

    written = 999;
    rc = wz_dissect_live_drain(h, from_file, 8, &written);
    CHECK(rc == WZ_DISSECT_OK, "replay drain rc=%d", rc);
    /* THE POPULATION. A replay that parsed the file and pushed nothing would
     * drain zero records and every comparison below would hold vacuously --
     * which is the shape this workspace refuses to call green. */
    CHECK(written == 3, "expected 3 records from a 3-packet capture, got %zu",
          written);

    /* The same three frames, at the same instants, through the door that was
     * already there. */
    rc = wz_dissect_live_open(WZ_DISSECT_LIMITS_NONE, &live);
    CHECK(rc == WZ_DISSECT_OK, "control live_open rc=%d", rc);
    for (i = 0; i < 3; i++) {
        rc = wz_dissect_live_push(live, 1 /* ETHERNET */,
                                  (uint64_t)(i + 1) * 1000000u, frame, frame_len);
        CHECK(rc == WZ_DISSECT_OK, "control push %zu rc=%d", i, rc);
    }
    written = 999;
    rc = wz_dissect_live_drain(live, from_live, 8, &written);
    CHECK(rc == WZ_DISSECT_OK, "control drain rc=%d", rc);
    CHECK(written == 3, "the control arm must decode 3 too, got %zu", written);

    /* FIELD FOR FIELD. `flow_id` and `list_id` are the two a handle assigns
     * from its own counter, so they are compared across the arms rather than
     * to a constant -- two handles that saw the same one conversation must
     * have numbered it the same way. */
    for (i = 0; i < 3; i++) {
        CHECK(from_file[i].kind == WZ_DISSECT_KIND_KEEPALIVE,
              "record %zu kind=%u, expected KEEPALIVE", i,
              (unsigned)from_file[i].kind);
        CHECK(from_file[i].origin == WZ_DISSECT_ORIGIN_DATAGRAM,
              "record %zu origin=%u, expected DATAGRAM", i,
              (unsigned)from_file[i].origin);
        CHECK(from_file[i].anchor_space == WZ_DISSECT_ANCHOR_PACKET,
              "a datagram message anchors to a packet index");
        /* The FILE's packet ordinal is the anchor, exactly as a push ordinal
         * is on a live handle. */
        CHECK(from_file[i].anchor == (uint64_t)i, "record %zu anchor=%llu", i,
              (unsigned long long)from_file[i].anchor);
        CHECK(from_file[i].ts_ns == (uint64_t)(i + 1) * 1000000u,
              "record %zu ts_ns=%llu, the capture's own instant", i,
              (unsigned long long)from_file[i].ts_ns);
        CHECK(from_file[i].ts_ns == from_live[i].ts_ns &&
                  from_file[i].flow_id == from_live[i].flow_id &&
                  from_file[i].list_id == from_live[i].list_id &&
                  from_file[i].anchor == from_live[i].anchor &&
                  from_file[i].unit_len == from_live[i].unit_len &&
                  from_file[i].batch_index == from_live[i].batch_index &&
                  from_file[i].unit_offset == from_live[i].unit_offset &&
                  from_file[i].direction == from_live[i].direction &&
                  from_file[i].anchor_space == from_live[i].anchor_space &&
                  from_file[i].origin == from_live[i].origin &&
                  from_file[i].kind == from_live[i].kind &&
                  from_file[i].flags == from_live[i].flags,
              "record %zu differs between the file arm and the live arm", i);
    }
    wz_dissect_live_close(live);

    /* THE HANDLE IS AN ORDINARY LIVE HANDLE, and its coordinates CONTINUE. A
     * replay that left the packet counter at zero would anchor this push onto
     * the file's own packet 0, and a consumer would read two distinct messages
     * as one -- the exact merge `list_id` exists to prevent, arriving through
     * the other coordinate instead. */
    rc = wz_dissect_live_push(h, 1, 9000000u, frame, frame_len);
    CHECK(rc == WZ_DISSECT_OK, "push onto a replayed handle rc=%d", rc);
    written = 999;
    rc = wz_dissect_live_drain(h, from_file, 8, &written);
    CHECK(rc == WZ_DISSECT_OK, "post-replay drain rc=%d", rc);
    CHECK(written == 1, "one push is one record, got %zu", written);
    CHECK(from_file[0].anchor == 3,
          "a push after a 3-packet replay anchors at 3, got %llu",
          (unsigned long long)from_file[0].anchor);
    CHECK(wz_dissect_live_lost(h) == 0, "nothing was discarded, got %llu",
          (unsigned long long)wz_dissect_live_lost(h));
    wz_dissect_live_close(h);

    /* A DAMAGED capture is a CODE, not a crash and not an empty handle. */
    h = NULL;
    rc = wz_dissect_pcap_replay(truncated, sizeof truncated,
                                WZ_DISSECT_LIMITS_NONE, &h);
    CHECK(rc == WZ_DISSECT_ERR_BAD_CAPTURE, "truncated replay rc=%d", rc);
    CHECK(h == NULL, "a bad capture handed back a handle");

    /* Nulls are refused before anything is dereferenced. */
    rc = wz_dissect_pcap_replay(NULL, 0, WZ_DISSECT_LIMITS_NONE, &h);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null bytes replay rc=%d", rc);
    rc = wz_dissect_pcap_replay(file, file_len, WZ_DISSECT_LIMITS_NONE, NULL);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null out replay rc=%d", rc);
    return 0;
}

/* R2373 (open-debt item 661) -- A CONTAINER THAT IS STILL BEING WRITTEN,
 * driven from C.
 *
 * The door above closes the FROZEN case by handing back a new handle. This one
 * continues an existing handle as a writer appends, which is the case a capture
 * backend built out of two processes is actually in: a privileged helper
 * appends to a pcapng and the reader maps the same file up to a cursor the
 * helper publishes after each complete block.
 *
 * THE POPULATION IS THE FILE'S OWN LENGTH. Every prefix, byte by byte, rather
 * than a handful of offsets someone thought were interesting -- a record header
 * cut between two of its fields, a packet cut inside its payload and a prefix
 * one byte short of a record's end are all in it because they exist. The
 * assertion at every one of them is the same: two calls must yield exactly what
 * one call yields.
 *
 * The container here is a CLASSIC pcap, deliberately. The Rust sweep beside
 * this one walks a pcapng, and a door that resumed correctly in one container
 * and not the other would pass either test alone. */
static int check_follow_door(void) {
    wz_dissect_live *h = NULL;
    unsigned char frame[64];
    unsigned char file[24 + 3 * (16 + 64)];
    wz_dissect_record whole[8];
    wz_dissect_record part[8];
    size_t frame_len;
    size_t file_len;
    size_t written = 999;
    size_t whole_written;
    size_t cut;
    size_t i;
    size_t read = 0;
    size_t resumed_after_a_partial_record = 0;
    int rc;

    frame_len = udp_keepalive_frame(frame);
    file_len = pcap_of_frames(file, frame, frame_len, 3);

    /* What the whole container yields in ONE call, which every split must
     * reproduce. */
    rc = wz_dissect_live_open(WZ_DISSECT_LIMITS_NONE, &h);
    CHECK(rc == WZ_DISSECT_OK, "follow live_open rc=%d", rc);
    rc = wz_dissect_live_follow(h, file, file_len);
    CHECK(rc == WZ_DISSECT_OK, "one-shot follow rc=%d", rc);
    whole_written = 999;
    rc = wz_dissect_live_drain(h, whole, 8, &whole_written);
    CHECK(rc == WZ_DISSECT_OK, "one-shot drain rc=%d", rc);
    /* THE POPULATION. A follow that parsed nothing would drain zero records and
     * every comparison below would hold vacuously. */
    CHECK(whole_written == 3, "expected 3 records from a 3-packet container, "
                              "got %zu", whole_written);
    wz_dissect_live_close(h);

    for (cut = 0; cut <= file_len; cut++) {
        size_t total = 0;
        h = NULL;
        rc = wz_dissect_live_open(WZ_DISSECT_LIMITS_NONE, &h);
        CHECK(rc == WZ_DISSECT_OK, "live_open at cut %zu rc=%d", cut, rc);

        /* EVERY prefix is legal, whatever it ends in. A door that refused one
         * ending mid-record would hand the alignment rule back to the caller,
         * which is pcap format knowledge outside this library again. */
        rc = wz_dissect_live_follow(h, file, cut);
        CHECK(rc == WZ_DISSECT_OK, "follow of a %zu-byte prefix rc=%d", cut, rc);
        /* (ABI 39) -- and the figure that tells a cut from a boundary: what was
         * read never exceeds what was handed over, falls short of the whole
         * container for every prefix of it, and equals it for the whole one. */
        read = 999;
        rc = wz_dissect_live_followed(h, &read);
        CHECK(rc == WZ_DISSECT_OK, "followed at cut %zu rc=%d", cut, rc);
        CHECK(read <= cut, "followed says %zu read of a %zu-byte prefix", read, cut);
        CHECK((cut == file_len) == (read == file_len),
              "followed=%zu of %zu at cut %zu: the whole container is read "
              "exactly when all of it was handed over", read, file_len, cut);
        written = 999;
        rc = wz_dissect_live_drain(h, part, 8, &written);
        CHECK(rc == WZ_DISSECT_OK, "drain at cut %zu rc=%d", cut, rc);
        CHECK(written <= whole_written,
              "a prefix yielded %zu records, more than the whole container's "
              "%zu", written, whole_written);
        for (i = 0; i < written; i++) {
            CHECK(part[i].anchor == whole[total + i].anchor,
                  "at cut %zu record %zu anchored at %llu, not %llu", cut, i,
                  (unsigned long long)part[i].anchor,
                  (unsigned long long)whole[total + i].anchor);
            CHECK(part[i].kind == whole[total + i].kind,
                  "at cut %zu record %zu is kind %u, not %u", cut, i,
                  (unsigned)part[i].kind, (unsigned)whole[total + i].kind);
        }
        total = written;
        if (total < whole_written) {
            resumed_after_a_partial_record++;
        }

        rc = wz_dissect_live_follow(h, file, file_len);
        CHECK(rc == WZ_DISSECT_OK, "follow of the whole after cut %zu rc=%d",
              cut, rc);
        written = 999;
        rc = wz_dissect_live_drain(h, part, 8, &written);
        CHECK(rc == WZ_DISSECT_OK, "second drain at cut %zu rc=%d", cut, rc);
        for (i = 0; i < written; i++) {
            CHECK(total + i < whole_written,
                  "a container split at byte %zu yielded more than %zu records:"
                  " a message was decoded twice", cut, whole_written);
            CHECK(part[i].anchor == whole[total + i].anchor,
                  "at cut %zu resumed record %zu anchored at %llu, not %llu -- "
                  "a coordinate the first call already spent", cut, i,
                  (unsigned long long)part[i].anchor,
                  (unsigned long long)whole[total + i].anchor);
        }
        total += written;
        CHECK(total == whole_written,
              "a container split at byte %zu yielded %zu records against %zu "
              "read in one go: a message was lost at the seam", cut, total,
              whole_written);
        CHECK(wz_dissect_live_lost(h) == 0,
              "nothing was discarded at cut %zu, got %llu", cut,
              (unsigned long long)wz_dissect_live_lost(h));
        wz_dissect_live_close(h);
    }
    CHECK(resumed_after_a_partial_record > 0,
          "every prefix of this container decoded the whole of it, so the "
          "resumption this door exists for was never exercised");

    /* A CONTAINER THAT SHRANK is its own code. The capture is fine; the buffer
     * is a different one, and reporting it as a parse failure would send a
     * consumer to inspect bytes that are correct. */
    h = NULL;
    rc = wz_dissect_live_open(WZ_DISSECT_LIMITS_NONE, &h);
    CHECK(rc == WZ_DISSECT_OK, "shrink live_open rc=%d", rc);
    rc = wz_dissect_live_follow(h, file, file_len);
    CHECK(rc == WZ_DISSECT_OK, "shrink setup follow rc=%d", rc);
    rc = wz_dissect_live_follow(h, file, file_len - 1);
    CHECK(rc == WZ_DISSECT_ERR_CONTAINER_SHRANK, "shrunk follow rc=%d", rc);
    /* And the handle still works: the refusal was about the argument. */
    rc = wz_dissect_live_follow(h, file, file_len);
    CHECK(rc == WZ_DISSECT_OK, "follow after a refused shrink rc=%d", rc);
    wz_dissect_live_close(h);

    /* Nulls are refused before anything is dereferenced. */
    rc = wz_dissect_live_follow(NULL, file, file_len);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null handle follow rc=%d", rc);
    h = NULL;
    rc = wz_dissect_live_open(WZ_DISSECT_LIMITS_NONE, &h);
    CHECK(rc == WZ_DISSECT_OK, "null-arg live_open rc=%d", rc);
    rc = wz_dissect_live_follow(h, NULL, 0);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null bytes follow rc=%d", rc);
    /* (ABI 39) -- the figure's own nulls, and 0 for a handle that has read
     * nothing, which is not an error. */
    read = 999;
    rc = wz_dissect_live_followed(h, &read);
    CHECK(rc == WZ_DISSECT_OK && read == 0, "followed on a fresh handle rc=%d read=%zu",
          rc, read);
    rc = wz_dissect_live_followed(NULL, &read);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null handle followed rc=%d", rc);
    rc = wz_dissect_live_followed(h, NULL);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null out followed rc=%d", rc);
    /* (ABI 40) -- the selector memories: nulls refused, `*out` untouched on a
     * refusal, the count held to 1..=64 and the number in effect written. */
    {
        size_t in_effect = 999;
        rc = wz_dissect_live_set_selector_memories(NULL, 2, &in_effect);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && in_effect == 999,
              "null handle selector memories rc=%d out=%zu", rc, in_effect);
        rc = wz_dissect_live_set_selector_memories(h, 2, NULL);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null out selector memories rc=%d", rc);
        rc = wz_dissect_live_set_selector_memories(h, 0, &in_effect);
        CHECK(rc == WZ_DISSECT_OK && in_effect == 1,
              "0 selector memories rc=%d in effect %zu", rc, in_effect);
        rc = wz_dissect_live_set_selector_memories(h, 3, &in_effect);
        CHECK(rc == WZ_DISSECT_OK && in_effect == 3,
              "3 selector memories rc=%d in effect %zu", rc, in_effect);
        rc = wz_dissect_live_set_selector_memories(h, 1000, &in_effect);
        CHECK(rc == WZ_DISSECT_OK && in_effect == 64,
              "1000 selector memories rc=%d in effect %zu", rc, in_effect);
    }
    /* (ABI 42) -- the progress hook: a null handle is refused, and a null callback
     * clears the hook and is accepted. */
    rc = wz_dissect_live_set_progress(NULL, NULL, NULL);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null handle set_progress rc=%d", rc);
    rc = wz_dissect_live_set_progress(h, NULL, NULL);
    CHECK(rc == WZ_DISSECT_OK, "clearing the progress hook rc=%d", rc);
    CHECK(WZ_DISSECT_ERR_CANCELLED == -11, "the cancelled code moved");
    /* (ABI 41) -- the windowed since door refuses what the door it widens refuses,
     * and hands back no string on a refusal. */
    {
        char *doc = NULL;
        rc = wz_dissect_live_fields_since_window(NULL, NULL, 0, "", 0, 3, &doc);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && doc == NULL,
              "null handle fields_since_window rc=%d", rc);
        rc = wz_dissect_live_fields_since_window(h, NULL, 0, NULL, 0, 3, &doc);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && doc == NULL,
              "null declarations fields_since_window rc=%d", rc);
        rc = wz_dissect_live_fields_since_window(h, NULL, 0, "", 0, 3, NULL);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG,
              "null out fields_since_window rc=%d", rc);
    }
    /* (ABI 53) -- the values door: each pointer refused when null, a path list
     * that names nothing and a selector that does not parse refused by their own
     * codes, and a good call answers the document with its revision. */
    {
        char *doc = NULL;
        rc = wz_dissect_live_field_values_since(NULL, "", "", "1", 0, &doc);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && doc == NULL,
              "null handle field_values_since rc=%d", rc);
        rc = wz_dissect_live_field_values_since(h, NULL, "", "1", 0, &doc);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && doc == NULL,
              "null declarations field_values_since rc=%d", rc);
        rc = wz_dissect_live_field_values_since(h, "", NULL, "1", 0, &doc);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && doc == NULL,
              "null selector field_values_since rc=%d", rc);
        rc = wz_dissect_live_field_values_since(h, "", "", NULL, 0, &doc);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && doc == NULL,
              "null paths field_values_since rc=%d", rc);
        rc = wz_dissect_live_field_values_since(h, "", "", "1", 0, NULL);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null out field_values_since rc=%d", rc);
        rc = wz_dissect_live_field_values_since(h, "", "", "", 0, &doc);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && doc == NULL,
              "empty path list field_values_since rc=%d", rc);
        rc = wz_dissect_live_field_values_since(h, "", "key ==", "1", 0, &doc);
        CHECK(rc == WZ_DISSECT_ERR_SELECTOR && doc == NULL,
              "bad selector field_values_since rc=%d", rc);
        rc = wz_dissect_live_field_values_since(h, "demo/**=nosuch", "", "1", 0, &doc);
        CHECK(rc == WZ_DISSECT_ERR_DECLARATION && doc == NULL,
              "bad declarations field_values_since rc=%d", rc);
        rc = wz_dissect_live_field_values_since(h, "demo/**=protobuf", "", "1", 0, &doc);
        CHECK(rc == WZ_DISSECT_OK && doc != NULL, "field_values_since rc=%d", rc);
        CHECK(strncmp(doc,
                      "{\"document\":{\"name\":\"field_values\",\"revision\":10},",
                      strlen("{\"document\":{\"name\":\"field_values\",\"revision\":10},")) ==
                  0,
              "the values document opens with its revision: %s", doc);
        wz_dissect_string_free(doc);
        doc = NULL;

        /* (ABI 59) -- the windowed values door refuses what the door it widens
         * refuses, with no string, and a window of 0 is that door's document. */
        rc = wz_dissect_live_field_values_since_window(NULL, "", "", "1", 0, 3, &doc);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && doc == NULL,
              "null handle field_values_since_window rc=%d", rc);
        rc = wz_dissect_live_field_values_since_window(h, "", "", NULL, 0, 3, &doc);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && doc == NULL,
              "null paths field_values_since_window rc=%d", rc);
        rc = wz_dissect_live_field_values_since_window(h, "", "", "1", 0, 3, NULL);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG,
              "null out field_values_since_window rc=%d", rc);
        rc = wz_dissect_live_field_values_since_window(h, "", "key ==", "1", 0, 3, &doc);
        CHECK(rc == WZ_DISSECT_ERR_SELECTOR && doc == NULL,
              "bad selector field_values_since_window rc=%d", rc);
        rc = wz_dissect_live_field_values_since_window(h, "demo/**=nosuch", "", "1", 0, 3,
                                                       &doc);
        CHECK(rc == WZ_DISSECT_ERR_DECLARATION && doc == NULL,
              "bad declarations field_values_since_window rc=%d", rc);
        rc = wz_dissect_live_field_values_since_window(h, "demo/**=protobuf", "", "1", 0,
                                                       0, &doc);
        CHECK(rc == WZ_DISSECT_OK && doc != NULL,
              "field_values_since_window rc=%d", rc);
        CHECK(strncmp(doc,
                      "{\"document\":{\"name\":\"field_values\",\"revision\":10},",
                      strlen("{\"document\":{\"name\":\"field_values\",\"revision\":10},")) ==
                  0,
              "the windowed door writes the same document: %s", doc);
        wz_dissect_string_free(doc);
        doc = NULL;

        /* (ABI 74) -- the values asked for by questions that name their keys:
         * the struct at the offsets the library reads it by, a question without
         * a path and a key expression that is none refused, a question without
         * a key taken, and the document at its revision. */
        {
            static const wz_dissect_value_question ask[2] = {{"1", NULL},
                                                             {"2", "demo/**"}};
            static const wz_dissect_value_question no_path[1] = {{NULL, "demo/a"}};
            static const wz_dissect_value_question bad_key[1] = {{"1", "demo//a"}};
            CHECK(sizeof(wz_dissect_value_question) == 2 * sizeof(void *),
                  "value_question is %zu bytes", sizeof(wz_dissect_value_question));
            CHECK(offsetof(wz_dissect_value_question, path) == 0,
                  "value_question path offset");
            CHECK(offsetof(wz_dissect_value_question, keyexpr) == sizeof(void *),
                  "value_question keyexpr offset");
            rc = wz_dissect_live_field_values_asked(NULL, "", "", ask, 2, 16, 0, 3, &doc);
            CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && doc == NULL,
                  "null handle field_values_asked rc=%d", rc);
            rc = wz_dissect_live_field_values_asked(h, "", "", NULL, 0, 16, 0, 3, &doc);
            CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && doc == NULL,
                  "no question field_values_asked rc=%d", rc);
            rc = wz_dissect_live_field_values_asked(h, "", "", no_path, 1, 16, 0, 3, &doc);
            CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && doc == NULL,
                  "a question without a path rc=%d", rc);
            rc = wz_dissect_live_field_values_asked(h, "", "", bad_key, 1, 16, 0, 3, &doc);
            CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && doc == NULL,
                  "a question whose key is none rc=%d", rc);
            rc = wz_dissect_live_field_values_asked(h, "demo/**=protobuf", "", ask, 2, 16,
                                                    0, 3, &doc);
            CHECK(rc == WZ_DISSECT_OK && doc != NULL &&
                      strstr(doc, "\"name\":\"field_values\",\"revision\":10}") != NULL,
                  "field_values_asked rc=%d", rc);
            wz_dissect_string_free(doc);
        }
    }
    /* (ABI 55) -- the row-facts door: each pointer refused when null, a refused
     * declaration text leaves `needed` at 0, a short buffer is written nothing
     * and the handle keeps the document for the take, and the bytes are a CBOR
     * map that names the document. */
    {
        unsigned char small[4] = {0xEE, 0xEE, 0xEE, 0xEE};
        unsigned char big[4096];
        size_t needed = 999;
        rc = wz_dissect_live_row_facts_since(NULL, NULL, 0, "", 0, 0, NULL, 0, &needed);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null handle row_facts_since rc=%d", rc);
        rc = wz_dissect_live_row_facts_since(h, NULL, 0, NULL, 0, 0, NULL, 0, &needed);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null declarations row_facts_since rc=%d",
              rc);
        rc = wz_dissect_live_row_facts_since(h, NULL, 0, "", 0, 0, NULL, 0, NULL);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null needed row_facts_since rc=%d", rc);
        rc = wz_dissect_live_row_facts_since(h, NULL, 0, "", 0, 0, NULL, 3, &needed);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null out with a cap row_facts_since rc=%d",
              rc);
        needed = 999;
        rc = wz_dissect_live_row_facts_since(h, NULL, 0, "demo/**=nosuch", 0, 0, NULL, 0,
                                             &needed);
        CHECK(rc == WZ_DISSECT_ERR_DECLARATION && needed == 0,
              "bad declarations row_facts_since rc=%d needed=%zu", rc, needed);
        rc = wz_dissect_live_row_facts_since(h, NULL, 0, "", 0, 0, small, sizeof small,
                                             &needed);
        CHECK(rc == WZ_DISSECT_OK && needed > sizeof small && needed <= sizeof big,
              "row_facts_since rc=%d needed=%zu", rc, needed);
        CHECK(small[0] == 0xEE, "a short buffer was written");
        {
            size_t held = 0;
            rc = wz_dissect_live_row_facts_take(h, small, sizeof small, &held);
            CHECK(rc == WZ_DISSECT_OK && held == needed && small[0] == 0xEE,
                  "a short take rc=%d held=%zu", rc, held);
            rc = wz_dissect_live_row_facts_take(h, big, sizeof big, &held);
            CHECK(rc == WZ_DISSECT_OK && held == needed, "the take rc=%d held=%zu", rc, held);
            CHECK((big[0] >> 5) == 5, "the document is a CBOR map: 0x%02x", big[0]);
            {
                const char *name = "row_facts";
                int named = 0;
                for (size_t i = 0; i + strlen(name) <= held; i++) {
                    if (memcmp(big + i, name, strlen(name)) == 0) {
                        named = 1;
                        break;
                    }
                }
                CHECK(named, "the document names itself row_facts");
            }
            rc = wz_dissect_live_row_facts_take(h, big, sizeof big, &held);
            CHECK(rc == WZ_DISSECT_OK && held == 0, "a second take rc=%d held=%zu", rc, held);
            rc = wz_dissect_live_row_facts_take(NULL, big, sizeof big, &held);
            CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null handle take rc=%d", rc);
            rc = wz_dissect_live_row_facts_take(h, NULL, 3, &held);
            CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null out take rc=%d", rc);
            rc = wz_dissect_live_row_facts_take(h, big, sizeof big, NULL);
            CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null needed take rc=%d", rc);
        }
        /* A buffer that holds it: written at once, and nothing left to take. */
        rc = wz_dissect_live_row_facts_since(h, NULL, 0, "", 0, 0, big, sizeof big, &needed);
        CHECK(rc == WZ_DISSECT_OK && needed > 0 && (big[0] >> 5) == 5,
              "row_facts_since into a big buffer rc=%d needed=%zu", rc, needed);
        {
            size_t held = 999;
            rc = wz_dissect_live_row_facts_take(h, NULL, 0, &held);
            CHECK(rc == WZ_DISSECT_OK && held == 0, "nothing kept rc=%d held=%zu", rc, held);
        }
        /* (ABI 69) -- the flagged door: with no flag it is the door above, byte
         * for byte; a bit this build does not know is refused with `needed`
         * 0; the flag that leaves out the heads a consumer holds is known. */
        {
            static unsigned char flagged[4096];
            size_t flagged_needed = 999;
            rc = wz_dissect_live_row_facts_since_flagged(h, NULL, 0, "", 0, 0, 0, flagged,
                                                         sizeof flagged, &flagged_needed);
            CHECK(rc == WZ_DISSECT_OK && flagged_needed == needed &&
                      memcmp(flagged, big, needed) == 0,
                  "row_facts_since_flagged with no flag rc=%d needed=%zu, %zu before", rc,
                  flagged_needed, needed);
            flagged_needed = 999;
            rc = wz_dissect_live_row_facts_since_flagged(h, NULL, 0, "", 0, 0, 0x80000000u,
                                                         flagged, sizeof flagged,
                                                         &flagged_needed);
            CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && flagged_needed == 0,
                  "an unknown flag rc=%d needed=%zu", rc, flagged_needed);
            rc = wz_dissect_live_row_facts_since_flagged(
                h, NULL, 0, "", 0, 0, WZ_DISSECT_ROW_FACTS_CHANGED_HEADS, flagged,
                sizeof flagged, &flagged_needed);
            CHECK(rc == WZ_DISSECT_OK && flagged_needed > 0 && (flagged[0] >> 5) == 5,
                  "row_facts_since_flagged with the flag rc=%d needed=%zu", rc,
                  flagged_needed);
            rc = wz_dissect_live_row_facts_since_flagged(NULL, NULL, 0, "", 0, 0, 0, NULL, 0,
                                                         &flagged_needed);
            CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null handle flagged rc=%d", rc);
            /* (ABI 74) -- the limited door: with no limit it is the flagged
             * door, byte for byte, and it refuses what that door refuses. */
            rc = wz_dissect_live_row_facts_since_flagged(h, NULL, 0, "", 0, 0, 0, big,
                                                         sizeof big, &needed);
            CHECK(rc == WZ_DISSECT_OK, "row_facts_since_flagged again rc=%d", rc);
            rc = wz_dissect_live_row_facts_limited(h, NULL, 0, "", 0, 0, 0, 0, flagged,
                                                   sizeof flagged, &flagged_needed);
            CHECK(rc == WZ_DISSECT_OK && flagged_needed == needed &&
                      memcmp(flagged, big, needed) == 0,
                  "row_facts_limited with no limit rc=%d needed=%zu, %zu before", rc,
                  flagged_needed, needed);
            rc = wz_dissect_live_row_facts_limited(h, NULL, 0, "", 0, 0, 0x80000000u, 16,
                                                   flagged, sizeof flagged, &flagged_needed);
            CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && flagged_needed == 0,
                  "an unknown flag under a limit rc=%d needed=%zu", rc, flagged_needed);
            rc = wz_dissect_live_row_facts_limited(h, NULL, 0, "", 0, 0, 0, 16, flagged,
                                                   sizeof flagged, &flagged_needed);
            CHECK(rc == WZ_DISSECT_OK && flagged_needed > 0 && (flagged[0] >> 5) == 5,
                  "row_facts_limited rc=%d needed=%zu", rc, flagged_needed);
            /* (ABI 70) Numbered keys: the document named in text, whose last
             * member is the key table, at the revision of the text-key document
             * in `big`, as the header promises. The revision is this consumer's
             * own literal, as the documents' further down are: 47, where a
             * key let go of for a ceiling was told from one never declared. */
            rc = wz_dissect_live_row_facts_since_flagged(
                h, NULL, 0, "", 0, 0,
                WZ_DISSECT_ROW_FACTS_CHANGED_HEADS | WZ_DISSECT_ROW_FACTS_NUMBERED_KEYS,
                flagged, sizeof flagged, &flagged_needed);
            CHECK(rc == WZ_DISSECT_OK && flagged_needed > 0 && (flagged[0] >> 5) == 5,
                  "row_facts_since_flagged with numbered keys rc=%d needed=%zu", rc,
                  flagged_needed);
            {
                static const unsigned char revision[] = {0x68, 'r', 'e', 'v', 'i', 's',
                                                         'i',  'o', 'n', 0x18, 47};
                static const unsigned char table[] = {0x64, 'k', 'e', 'y', 's'};
                int text_at = 0, numbered_at = 0, keyed = 0;
                for (size_t i = 0; i + sizeof revision <= needed; i++) {
                    if (memcmp(big + i, revision, sizeof revision) == 0) {
                        text_at = 1;
                        break;
                    }
                }
                for (size_t i = 0; i + sizeof revision <= flagged_needed; i++) {
                    if (memcmp(flagged + i, revision, sizeof revision) == 0) {
                        numbered_at = 1;
                        break;
                    }
                }
                for (size_t i = 0; i + sizeof table <= flagged_needed; i++) {
                    if (memcmp(flagged + i, table, sizeof table) == 0) {
                        keyed = 1;
                        break;
                    }
                }
                CHECK(text_at && numbered_at && keyed,
                      "row facts at revision 47: text keys %d, numbered keys %d, a key "
                      "table %d",
                      text_at, numbered_at, keyed);
            }
        }
    }
    wz_dissect_live_close(h);
    return 0;
}

/* (ABI 25) -- THE LAYOUT OF wz_dissect_proto_file, and it runs FIRST in main,
 * before any call that hands the library one. The struct is raw memory a
 * consumer fills by offset: a field moved in the header would not fail to
 * compile, it would make the library read a length as a pointer. Checked ahead
 * of the first use so the report is a named offset and not a crash. Pointer-
 * sized fields only, so these hold on a 32-bit target too. */
static int check_proto_file_layout(void) {
    CHECK(sizeof(wz_dissect_proto_file) == 3 * sizeof(void *),
          "proto_file is %zu bytes", sizeof(wz_dissect_proto_file));
    CHECK(offsetof(wz_dissect_proto_file, name) == 0, "proto_file name offset");
    CHECK(offsetof(wz_dissect_proto_file, text) == sizeof(void *),
          "proto_file text offset");
    CHECK(offsetof(wz_dissect_proto_file, text_len) == 2 * sizeof(void *),
          "proto_file text_len offset");
    CHECK(sizeof(wz_dissect_proto_binding) == 2 * sizeof(void *),
          "proto_binding is %zu bytes", sizeof(wz_dissect_proto_binding));
    CHECK(offsetof(wz_dissect_proto_binding, key_pattern) == 0,
          "proto_binding key_pattern offset");
    CHECK(offsetof(wz_dissect_proto_binding, root_message) == sizeof(void *),
          "proto_binding root_message offset");
    return 0;
}

/* (ABI 25) -- THE .proto DOOR, driven from C the way a consumer with an "add
 * from file" will: the files are bytes it already read, the schema reaches the
 * existing declaration doors unchanged, and a refusal is a verdict with a
 * place in a file. The Rust side owns the language (what is read, what is
 * refused, the bounds); this owns that the struct, the symbol and the verdict
 * cross the boundary as the header says. */
static int check_proto_door(void) {
    char *doc = NULL;
    char *verdict = NULL;
    int rc;

    static const char root_text[] =
        "syntax = \"proto3\";\n"
        "package m;\n"
        "import \"common/stamp.proto\";\n"
        "message Root {\n"
        "  int32 id = 1;\n"
        "  common.Stamp at = 2;\n"
        "  map<string, int32> counts = 3;\n"
        "}\n";
    static const char stamp_text[] =
        "syntax = \"proto3\";\n"
        "package common;\n"
        "message Stamp { int64 secs = 1; }\n";
    wz_dissect_proto_file files[2];
    files[0].name = "m/root.proto";
    files[0].text = (const unsigned char *)root_text;
    files[0].text_len = sizeof root_text - 1;
    files[1].name = "common/stamp.proto";
    files[1].text = (const unsigned char *)stamp_text;
    files[1].text_len = sizeof stamp_text - 1;

    rc = wz_dissect_declarations_from_proto("demo/temp", "m.Root", files, 2, 0,
                                            &doc);
    CHECK(rc == WZ_DISSECT_OK, "from_proto rc=%d", rc);
    CHECK(doc != NULL, "OK came back with no string");
    CHECK(strstr(doc, "\"ok\":true") != NULL, "a valid schema was refused: %s",
          doc);
    /* Document revision 2: the text opens with one line per schema file the
     * root file reaches, in the order they were handed over, and the rule
     * names the root message, so the payload is read by its types. */
    CHECK(strstr(doc, "\"declarations\":\"#@m/root.proto=\\\"") != NULL,
          "the root file's line must open the text: %s", doc);
    CHECK(strstr(doc, "\\n#@common/stamp.proto=\\\"") != NULL,
          "the imported file's line must follow: %s", doc);
    /* A map is its repeated entry message: key is field 1, value is field 2. */
    CHECK(strstr(doc,
                 "\\ndemo/temp=protobuf@m.Root\\n"
                 "demo/temp:1=id\\n"
                 "demo/temp:2=at\\n"
                 "demo/temp:2.1=secs\\n"
                 "demo/temp:3=counts\\n"
                 "demo/temp:3.1=key\\n"
                 "demo/temp:3.2=value\\n\"") != NULL,
          "unexpected declarations: %s", doc);
    CHECK(strstr(doc, "\"installed\":9") != NULL, "unexpected count: %s", doc);
    wz_dissect_string_free(doc);

    /* What came out goes to the validation door unchanged, and it counts the
     * same lines. */
    rc = wz_dissect_declarations_diagnose(
        "demo/temp=protobuf\ndemo/temp:1=id\ndemo/temp:2=at\n"
        "demo/temp:2.1=secs\ndemo/temp:3=counts\ndemo/temp:3.1=key\n"
        "demo/temp:3.2=value\n",
        &verdict);
    CHECK(rc == WZ_DISSECT_OK, "diagnose rc=%d", rc);
    CHECK(strstr(verdict, "\"ok\":true") != NULL &&
              strstr(verdict, "\"installed\":7") != NULL,
          "the schema's declarations must install: %s", verdict);
    wz_dissect_string_free(verdict);

    /* An import the list does not hold is a verdict naming the import. */
    doc = NULL;
    rc = wz_dissect_declarations_from_proto("demo/temp", "m.Root", files, 1, 0,
                                            &doc);
    CHECK(rc == WZ_DISSECT_OK, "refused schema rc=%d", rc);
    CHECK(strstr(doc, "\"ok\":false") != NULL &&
              strstr(doc, "\"file\":\"m/root.proto\",\"line\":3,\"column\":1") !=
                  NULL &&
              strstr(doc, "\"message\":\"m/root.proto: line 3: ") != NULL,
          "a missing import must be blamed at its statement: %s", doc);
    CHECK(strstr(doc, "null") == NULL, "no key is ever null: %s", doc);
    wz_dissect_string_free(doc);

    /* A recursive message is refused with the cycle named, not looped on. */
    {
        static const char loop_text[] =
            "syntax = \"proto3\";\nmessage Node { repeated Node kids = 1; }\n";
        wz_dissect_proto_file loop;
        loop.name = "loop.proto";
        loop.text = (const unsigned char *)loop_text;
        loop.text_len = sizeof loop_text - 1;
        doc = NULL;
        rc = wz_dissect_declarations_from_proto("k", "Node", &loop, 1, 0, &doc);
        CHECK(rc == WZ_DISSECT_OK, "recursive schema rc=%d", rc);
        CHECK(strstr(doc, "contains itself") != NULL &&
                  strstr(doc, "Node -> Node") != NULL,
              "a recursive message must be named: %s", doc);
        wz_dissect_string_free(doc);
    }

    /* (ABI 73) -- TWO KEYS OF ONE SCHEMA, AND ONE NO MESSAGE IS NAMED FOR: the
     * files once, then each pair's lines, and the third pair a row. */
    {
        static const wz_dissect_proto_binding pairs[3] = {
            {"demo/temp", "m.Root"},
            {"demo/stamp", "common.Stamp"},
            {"demo/none", "m.None"},
        };
        doc = NULL;
        rc = wz_dissect_declarations_from_proto_many(pairs, 3, files, 2, 0, &doc);
        CHECK(rc == WZ_DISSECT_OK && doc != NULL, "from_proto_many rc=%d", rc);
        CHECK(strstr(doc, "\"ok\":true,\"declarations\":\"#@m/root.proto=") != NULL,
              "the files open the text: %s", doc);
        CHECK(strstr(doc, "demo/temp:3.2=value\\n"
                          "demo/stamp=protobuf@common.Stamp\\n"
                          "demo/stamp:1=secs\\n\",\"installed\":11,"
                          "\"refused\":[{\"pair\":2,\"file\":\"m/root.proto\","
                          "\"reason\":") != NULL,
              "the second pair's lines follow the first's, and the third is "
              "refused alone: %s", doc);
        wz_dissect_string_free(doc);

        doc = NULL;
        rc = wz_dissect_declarations_from_proto_many(NULL, 0, files, 2, 0, &doc);
        CHECK(rc == WZ_DISSECT_OK && doc != NULL &&
                  strstr(doc, "\"declarations\":\"\",\"installed\":0,"
                              "\"refused\":[]}") != NULL,
              "an empty list declares nothing: %s", doc ? doc : "(null)");
        wz_dissect_string_free(doc);

        doc = NULL;
        rc = wz_dissect_declarations_from_proto_many(NULL, 3, files, 2, 0, &doc);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && doc == NULL,
              "a null list with a count rc=%d", rc);
    }

    /* Caller bugs are the argument error, with no string handed back. */
    doc = NULL;
    rc = wz_dissect_declarations_from_proto("k", "m.Root", files, 2, 2, &doc);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && doc == NULL,
          "a root file outside the list rc=%d", rc);
    rc = wz_dissect_declarations_from_proto("k", "m.Root", NULL, 2, 0, &doc);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && doc == NULL,
          "a null file list rc=%d", rc);
    rc = wz_dissect_declarations_from_proto("k", "m.Root", files, 0, 0, &doc);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && doc == NULL,
          "an empty file list rc=%d", rc);
    return 0;
}

/* (ABI 54) -- A NODE'S LIFECYCLE ANSWER, read the way an observer that holds a
 * node's control pipe reads the line it answered with: the struct's layout as
 * the header spells it, a refusal's sentence and a status's members, a whoami
 * zid, an error word, the node's members in another order, and the argument
 * errors. The words are static: nothing here is freed. */
static int check_lifecycle_door(void) {
    wz_dissect_lifecycle_answer a = {.struct_size = sizeof a};
    int rc;

    CHECK(offsetof(wz_dissect_lifecycle_answer, struct_size) == 0,
          "struct_size offset");
    CHECK(offsetof(wz_dissect_lifecycle_answer, verdict) == sizeof(void *),
          "verdict offset");
    CHECK(offsetof(wz_dissect_lifecycle_answer, generation) == 4 * sizeof(void *),
          "generation offset");
    CHECK(offsetof(wz_dissect_lifecycle_answer, kind) == 4 * sizeof(void *) + 20,
          "kind offset");
    CHECK(offsetof(wz_dissect_lifecycle_answer, zid) == 4 * sizeof(void *) + 26,
          "zid offset");
    CHECK(sizeof(a.zid) == 33, "zid size");
    CHECK(sizeof(wz_dissect_lifecycle_answer) == 4 * sizeof(void *) + 64,
          "struct size");

    static const char reason[] = "the last chunk of the key is not a zid";
    static const char refused[] = "{\"verdict\":\"refused\",\"reason\":"
                                  "\"the last chunk of the key is not a zid\"}";
    rc = wz_dissect_lifecycle_read((const uint8_t *)refused, strlen(refused), &a);
    CHECK(rc == WZ_DISSECT_OK && a.kind == WZ_DISSECT_LIFECYCLE_VERDICT,
          "refused rc=%d kind=%d", rc, (int)a.kind);
    CHECK(strcmp(a.verdict, "refused") == 0 && strcmp(a.reason, reason) == 0 &&
              a.error == NULL,
          "a refusal carries its sentence byte for byte: %s", a.reason);

    static const char status[] = "{\"verdict\":\"status\",\"links\":{\"open\":1,"
                                 "\"closing\":0},\"intent\":true,\"machines\":[]}";
    rc = wz_dissect_lifecycle_read((const uint8_t *)status, strlen(status), &a);
    CHECK(rc == WZ_DISSECT_OK && a.kind == WZ_DISSECT_LIFECYCLE_VERDICT,
          "status rc=%d kind=%d", rc, (int)a.kind);
    CHECK(strcmp(a.verdict, "status") == 0 && a.has_held && a.open == 1 &&
              a.closing == 0 && a.has_intent && a.intent && !a.has_links,
          "status members");

    static const char whoami[] = "{\"zid\":\"a1b2\"}";
    rc = wz_dissect_lifecycle_read((const uint8_t *)whoami, strlen(whoami), &a);
    CHECK(rc == WZ_DISSECT_OK && a.kind == WZ_DISSECT_LIFECYCLE_WHOAMI &&
              strcmp(a.zid, "a1b2") == 0,
          "whoami kind=%d zid=%s", (int)a.kind, a.zid);

    static const char error[] = "{\"error\":\"unknown-command\"}";
    rc = wz_dissect_lifecycle_read((const uint8_t *)error, strlen(error), &a);
    CHECK(rc == WZ_DISSECT_OK && a.kind == WZ_DISSECT_LIFECYCLE_ERROR &&
              strcmp(a.error, "unknown-command") == 0 && a.verdict == NULL,
          "error kind=%d", (int)a.kind);

    static const char reordered[] = "{\"links\":2,\"verdict\":\"closing\"}";
    rc = wz_dissect_lifecycle_read((const uint8_t *)reordered, strlen(reordered),
                                   &a);
    CHECK(rc == WZ_DISSECT_OK && a.kind == WZ_DISSECT_LIFECYCLE_UNREADABLE &&
              a.verdict == NULL && !a.has_links,
          "another order is unreadable, kind=%d", (int)a.kind);
    rc = wz_dissect_lifecycle_read(NULL, 0, &a);
    CHECK(rc == WZ_DISSECT_OK && a.kind == WZ_DISSECT_LIFECYCLE_UNREADABLE,
          "no bytes is unreadable, rc=%d", rc);

    rc = wz_dissect_lifecycle_read(NULL, 3, &a);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null bytes rc=%d", rc);
    rc = wz_dissect_lifecycle_read((const uint8_t *)error, strlen(error), NULL);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null out rc=%d", rc);
    CHECK(a.struct_size == sizeof a, "the bytes written");
    a.struct_size = sizeof a - 1;
    rc = wz_dissect_lifecycle_read((const uint8_t *)error, strlen(error), &a);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG &&
              a.kind == WZ_DISSECT_LIFECYCLE_UNREADABLE,
          "a struct short of the base is refused unwritten rc=%d", rc);
    return 0;
}

/* (ABI 34) -- THE THREE DOORS OF A WRITE, driven from C the way a consumer that
 * builds a value and checks a key before sending it will: two key expressions
 * related, the declaration rule that covers a key, and a root message described
 * field by field. The Rust side owns the engines and the reader; this owns that
 * the symbols, the shared file struct, the verdicts and the memory rule cross
 * the boundary as the header says. */
static int check_relate_match_describe_doors(void) {
    char *doc = NULL;
    int rc;

    /* The relation is asked in a direction: `demo/$*` includes `demo/a`, and
     * `demo/a` does not include `demo/$*`. Both are asked, so a swapped pair of
     * arguments is the one that fails. */
    rc = wz_dissect_keyexpr_relate("demo/**", "demo/a", &doc);
    CHECK(rc == WZ_DISSECT_OK && doc != NULL, "relate rc=%d", rc);
    CHECK(strstr(doc, "\"name\":\"keyexpr_relate\"") != NULL &&
              strstr(doc, "\"ok\":true,\"includes\":true,\"intersects\":true") !=
                  NULL,
          "a wildcard key must include the key under it: %s", doc);
    wz_dissect_string_free(doc);
    doc = NULL;
    rc = wz_dissect_keyexpr_relate("demo/a", "demo/**", &doc);
    CHECK(rc == WZ_DISSECT_OK &&
              strstr(doc, "\"includes\":false,\"intersects\":true") != NULL,
          "a key must not include the wildcard over it: %s", doc);
    wz_dissect_string_free(doc);
    doc = NULL;
    rc = wz_dissect_keyexpr_relate("demo/a", "demo//b", &doc);
    CHECK(rc == WZ_DISSECT_OK &&
              strstr(doc, "\"ok\":false,\"which\":\"b\",\"chunk\":1,\"offset\":5,"
                          "\"reason\":\"empty_chunk\"") != NULL,
          "a refusal must name the side and the place: %s", doc);
    wz_dissect_string_free(doc);
    doc = NULL;
    rc = wz_dissect_keyexpr_relate(NULL, "demo/a", &doc);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && doc == NULL,
          "a NULL key is an argument error rc=%d", rc);

    /* The rule that covers a key is the first one written that does. */
    rc = wz_dissect_declarations_match("demo/**=protobuf\ndemo/a=json", "demo/a",
                                       &doc);
    CHECK(rc == WZ_DISSECT_OK && doc != NULL, "match rc=%d", rc);
    CHECK(strstr(doc, "\"matched\":{\"index\":0,\"pattern\":\"demo/**\","
                      "\"format\":\"protobuf\",\"schema\":null}") != NULL,
          "the first covering rule wins: %s", doc);
    wz_dissect_string_free(doc);
    doc = NULL;
    rc = wz_dissect_declarations_match("demo/a=json", "other/x", &doc);
    CHECK(rc == WZ_DISSECT_OK &&
              strstr(doc, "\"ok\":true,\"covered\":false}") != NULL &&
              strstr(doc, "\"matched\"") == NULL,
          "no covering rule is an answer and not a refusal: %s", doc);
    wz_dissect_string_free(doc);
    doc = NULL;
    rc = wz_dissect_declarations_match("demo/**=protobuf", "demo/*", &doc);
    CHECK(rc == WZ_DISSECT_OK &&
              strstr(doc, "\"ok\":false,\"which\":\"keyexpr\",\"chunk\":1,"
                          "\"offset\":5,") != NULL &&
              strstr(doc, "\"reason\"") == NULL,
          "a wildcard key must be refused without a reason: %s", doc);
    wz_dissect_string_free(doc);
    doc = NULL;
    rc = wz_dissect_declarations_match("not a declaration", "demo/a", &doc);
    CHECK(rc == WZ_DISSECT_OK &&
              strstr(doc, "\"which\":\"declarations\",\"line\":0,") != NULL,
          "a text that does not install must say so: %s", doc);
    wz_dissect_string_free(doc);
    doc = NULL;
    rc = wz_dissect_declarations_match("demo/a=json", NULL, &doc);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && doc == NULL,
          "a NULL key is an argument error rc=%d", rc);

    /* A root message described: the field rows say the type, the label, the
     * oneof and what an enum or a message points at. */
    static const char schema_text[] =
        "syntax = \"proto3\";\n"
        "package m;\n"
        "enum Mode { OFF = 0; ON = 1; }\n"
        "// One reading.\n"
        "message Root {\n"
        "  // The sensor.\n"
        "  uint32 sensor_id = 1 [(ext).int_size = IS_16, (ext).max = 8];\n"
        "  Mode mode = 2;\n"
        "  repeated sint32 samples = 3;\n"
        "  oneof pick { string name = 4; uint32 code = 5; }\n"
        "}\n";
    wz_dissect_proto_file file;
    file.name = "m/root.proto";
    file.text = (const unsigned char *)schema_text;
    file.text_len = sizeof schema_text - 1;
    rc = wz_dissect_proto_describe("m.Root", &file, 1, 0, &doc);
    CHECK(rc == WZ_DISSECT_OK && doc != NULL, "describe rc=%d", rc);
    CHECK(strstr(doc, "\"name\":\"proto_message\"") != NULL &&
              strstr(doc, "\"ok\":true,\"root\":\"m.Root\"") != NULL,
          "unexpected description: %s", doc);
    /* The `int_size` of an extension that is not nanopb's narrows nothing, so
     * the range is the uint32's own: only (nanopb), (nanopb_msgopt) and
     * (nanopb_fileopt) carry nanopb's options. */
    CHECK(strstr(doc, "{\"name\":\"sensor_id\",\"json_name\":\"sensorId\","
                      "\"number\":1,\"type\":\"uint32\",\"label\":\"singular\","
                      "\"oneof\":null,\"packed\":null,\"enum\":null,"
                      "\"message_type\":null,\"map\":null,"
                      "\"comment\":\" The sensor.\\n\",\"trailing_comment\":null,"
                      "\"options\":[{\"name\":\"(ext).int_size\","
                      "\"kind\":\"identifier\",\"value\":\"IS_16\","
                      "\"origin\":{\"class\":\"unresolved\",\"name\":null,"
                      "\"package\":null,\"file\":null}},"
                      "{\"name\":\"(ext).max\",\"kind\":\"integer\","
                      "\"value\":8,"
                      "\"origin\":{\"class\":\"unresolved\",\"name\":null,"
                      "\"package\":null,\"file\":null}}],"
                      "\"value_range\":{\"low\":0,\"high\":4294967295,"
                      "\"source\":\"type\"},\"value_range_refusal\":null}") != NULL,
          "a scalar row must carry every key: %s", doc);
    CHECK(strstr(doc, "\"comment\":\" One reading.\\n\"") != NULL,
          "a message row must carry the comment protoc attaches: %s", doc);
    CHECK(strstr(doc, "\"name\":\"mode\",\"json_name\":\"mode\",\"number\":2,"
                      "\"type\":\"enum\",\"label\":\"singular\",\"oneof\":null,"
                      "\"packed\":null") != NULL &&
              strstr(doc, "\"comment\":null,\"trailing_comment\":null,"
                          "\"options\":[],\"value_range\":null,"
                          "\"value_range_refusal\":\"enum\"}") != NULL,
          "a row without a comment or an option must say so: %s", doc);
    CHECK(strstr(doc, "\"type\":\"enum\"") != NULL &&
              strstr(doc, "\"enum\":{\"name\":\"m.Mode\",\"values\":[{\"name\":"
                          "\"OFF\",\"number\":0},{\"name\":\"ON\",\"number\":1}]}") !=
                  NULL,
          "an enum field must say its values: %s", doc);
    CHECK(strstr(doc, "\"type\":\"sint32\",\"label\":\"repeated\","
                      "\"oneof\":null,\"packed\":true") != NULL,
          "a repeated proto3 scalar is packed: %s", doc);
    CHECK(strstr(doc, "\"oneof\":\"pick\"") != NULL,
          "a oneof member must name its oneof: %s", doc);
    wz_dissect_string_free(doc);
    doc = NULL;

    /* A refused schema is a verdict with a place; the caller's bugs are the
     * argument error with no string handed back. */
    rc = wz_dissect_proto_describe("m.Missing", &file, 1, 0, &doc);
    CHECK(rc == WZ_DISSECT_OK &&
              strstr(doc, "\"ok\":false,\"file\":\"m/root.proto\"") != NULL,
          "a root that is not defined must be refused: %s", doc);
    wz_dissect_string_free(doc);
    doc = NULL;
    rc = wz_dissect_proto_describe("m.Root", &file, 1, 1, &doc);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && doc == NULL,
          "a root file outside the list rc=%d", rc);
    rc = wz_dissect_proto_describe("m.Root", NULL, 1, 0, &doc);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && doc == NULL,
          "a null file list rc=%d", rc);
    rc = wz_dissect_proto_describe("m.Root", &file, 0, 0, &doc);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && doc == NULL,
          "an empty file list rc=%d", rc);
    return 0;
}

/* (ABI 29) -- THE VALUE DOOR, driven from C the way a consumer that lets a
 * person fill in a message will: the schema is the file list the declaration
 * door takes, the values are the JSON text the person's form produced, the
 * bytes come back as hex in a document, and a refusal is a verdict with a place
 * in whichever text was wrong. The Rust side owns the wire format and the JSON
 * mapping; this owns that the symbol, the shared struct, the verdict and the
 * memory rule cross the boundary as the header says. */
static int check_proto_encode_door(void) {
    char *doc = NULL;
    int rc;

    static const char root_text[] =
        "syntax = \"proto3\";\n"
        "package m;\n"
        "import \"common/stamp.proto\";\n"
        "message Root {\n"
        "  int32 id = 1;\n"
        "  common.Stamp at = 2;\n"
        "  map<string, int32> counts = 3;\n"
        "}\n";
    static const char stamp_text[] =
        "syntax = \"proto3\";\n"
        "package common;\n"
        "message Stamp { int64 secs = 1; }\n";
    wz_dissect_proto_file files[2];
    files[0].name = "m/root.proto";
    files[0].text = (const unsigned char *)root_text;
    files[0].text_len = sizeof root_text - 1;
    files[1].name = "common/stamp.proto";
    files[1].text = (const unsigned char *)stamp_text;
    files[1].text_len = sizeof stamp_text - 1;

    /* 08 96 01 is the guide's int32 150; field 2 is the nested stamp (a 64-bit
     * value given as a string); field 3 is one map entry, key 1 and value 2. */
    rc = wz_dissect_proto_encode(
        "m.Root", files, 2, 0,
        "{\"id\":150,\"at\":{\"secs\":\"7\"},\"counts\":{\"a\":1}}", &doc);
    CHECK(rc == WZ_DISSECT_OK, "proto_encode rc=%d", rc);
    CHECK(doc != NULL, "OK came back with no string");
    CHECK(strstr(doc, "\"ok\":true") != NULL, "a valid message was refused: %s",
          doc);
    CHECK(strstr(doc, "\"payload\":\"089601120208071a050a01611001\"") != NULL &&
              strstr(doc, "\"payload_bytes\":14") != NULL,
          "unexpected bytes: %s", doc);
    wz_dissect_string_free(doc);

    /* A value that does not fit is a verdict that names the pointer, the field
     * and the one-line form. */
    doc = NULL;
    rc = wz_dissect_proto_encode("m.Root", files, 2, 0, "{\"id\":\"x\"}", &doc);
    CHECK(rc == WZ_DISSECT_OK, "refused value rc=%d", rc);
    CHECK(strstr(doc, "\"ok\":false") != NULL &&
              strstr(doc, "\"values_path\":\"/id\"") != NULL &&
              strstr(doc, "\"field\":\"m.Root.id\"") != NULL &&
              strstr(doc, "\"message\":\"values /id: ") != NULL,
          "a wrong value must be blamed at its pointer: %s", doc);
    CHECK(strstr(doc, "null") == NULL, "no key is ever null: %s", doc);
    wz_dissect_string_free(doc);

    /* Text that is not JSON is blamed at its byte. */
    doc = NULL;
    rc = wz_dissect_proto_encode("m.Root", files, 2, 0, "{\"id\":", &doc);
    CHECK(rc == WZ_DISSECT_OK, "non-JSON rc=%d", rc);
    CHECK(strstr(doc, "\"values_offset\":") != NULL &&
              strstr(doc, "\"values_path\"") == NULL,
          "a text that is not JSON must carry an offset: %s", doc);
    wz_dissect_string_free(doc);

    /* A schema the list cannot complete is blamed at its statement, as the
     * declaration door does, before the values are read at all. */
    doc = NULL;
    rc = wz_dissect_proto_encode("m.Root", files, 1, 0, "{", &doc);
    CHECK(rc == WZ_DISSECT_OK, "refused schema rc=%d", rc);
    CHECK(strstr(doc, "\"file\":\"m/root.proto\",\"line\":3,\"column\":1") !=
              NULL &&
              strstr(doc, "\"values_offset\"") == NULL,
          "a missing import must be blamed at its statement: %s", doc);
    wz_dissect_string_free(doc);

    /* Caller bugs are the argument error, with no string handed back. */
    doc = NULL;
    rc = wz_dissect_proto_encode("m.Root", files, 2, 2, "{}", &doc);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && doc == NULL,
          "a root file outside the list rc=%d", rc);
    rc = wz_dissect_proto_encode("m.Root", NULL, 2, 0, "{}", &doc);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && doc == NULL,
          "a null file list rc=%d", rc);
    rc = wz_dissect_proto_encode("m.Root", files, 0, 0, "{}", &doc);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && doc == NULL,
          "an empty file list rc=%d", rc);
    rc = wz_dissect_proto_encode("m.Root", files, 2, 0, NULL, &doc);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && doc == NULL,
          "null values rc=%d", rc);
    rc = wz_dissect_proto_encode(NULL, files, 2, 0, "{}", &doc);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && doc == NULL,
          "a null root message rc=%d", rc);
    rc = wz_dissect_proto_encode("m.Root", files, 2, 0, "{}", NULL);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "a null out rc=%d", rc);
    return 0;
}

/* (ABI 75) -- THE SAME MESSAGE IN STEPS, driven from C the way a consumer that
 * sends a large field will: one schema handle, a plan around a buffer it lends,
 * and the bytes in a buffer of its own. */
static int check_proto_plan_doors(void) {
    static const char text[] =
        "syntax = \"proto3\";\n"
        "message Frame { int32 id = 1; bytes image = 2; }\n";
    static const unsigned char want[] = {0x08, 0x07, 0x12, 0x03, 'a', 'b', 'c'};
    wz_dissect_proto_file file;
    wz_dissect_proto_schema *schema = NULL;
    wz_dissect_proto_plan *plan = NULL;
    wz_dissect_bytes image;
    unsigned char out[sizeof want];
    char *refusal = NULL;
    size_t length = 0;
    size_t needed = 0;
    int rc;

    CHECK(sizeof(wz_dissect_bytes) == 2 * sizeof(void *) &&
              offsetof(wz_dissect_bytes, bytes) == 0 &&
              offsetof(wz_dissect_bytes, len) == sizeof(void *),
          "wz_dissect_bytes is not a pointer and a length");

    file.name = "frame.proto";
    file.text = (const unsigned char *)text;
    file.text_len = sizeof text - 1;
    rc = wz_dissect_proto_schema_open(&file, 1, 0, &schema, &refusal);
    CHECK(rc == WZ_DISSECT_OK && schema != NULL && refusal == NULL,
          "schema_open rc=%d", rc);

    image.bytes = (const unsigned char *)"abc";
    image.len = 3;
    rc = wz_dissect_proto_plan_make(schema, "Frame",
                                    "{\"id\":7,\"image\":{\"@lent\":0}}", &image, 1,
                                    &plan, &length, &refusal);
    CHECK(rc == WZ_DISSECT_OK && plan != NULL && refusal == NULL,
          "plan_make rc=%d", rc);
    CHECK(length == sizeof want, "the plan is %zu bytes", length);
    rc = wz_dissect_proto_plan_write(plan, out, sizeof out, &needed);
    CHECK(rc == WZ_DISSECT_OK && needed == sizeof want &&
              memcmp(out, want, sizeof want) == 0,
          "unexpected bytes, rc=%d needed=%zu", rc, needed);
    wz_dissect_proto_plan_close(plan);

    /* A refusal is OK with no plan and the encode function's document. */
    rc = wz_dissect_proto_plan_make(schema, "Frame", "{\"id\":{\"@lent\":0}}",
                                    &image, 1, &plan, &length, &refusal);
    CHECK(rc == WZ_DISSECT_OK && plan == NULL && refusal != NULL && length == 0,
          "a refused plan rc=%d", rc);
    CHECK(strstr(refusal, "\"name\":\"proto_encode\",\"revision\":1") != NULL &&
              strstr(refusal, "\"values_path\":\"/id\"") != NULL,
          "unexpected refusal: %s", refusal);
    wz_dissect_string_free(refusal);
    wz_dissect_proto_schema_close(schema);
    return 0;
}

/* (ABI 26) -- THE PROTECTED-FRAME DOORS, driven from C the way a consumer that
 * both produces and analyses such frames will: the profile is text it holds,
 * the frame crosses as bytes, and a refusal is a verdict with a place in a
 * text. The Rust side owns the arithmetic (the CRC, the order it is fed, the
 * masks); this owns that the symbols, the verdicts and the memory rule cross
 * the boundary as the header says.
 *
 * The profile is a synthetic one. Its numbers are chosen to make the sums easy
 * to check by hand and are not any protocol's. */
static const char e2e_profile[] =
    "{\"name\":\"c-demo\","
    " \"fields\":["
    "  {\"name\":\"crc\",\"bytes\":2},"
    "  {\"name\":\"length\",\"bytes\":1},"
    "  {\"name\":\"counter\",\"bytes\":1},"
    "  {\"name\":\"ident\",\"bytes\":2,\"xor\":\"0x00FF\","
    "   \"split\":[{\"name\":\"hi\",\"lsb\":8,\"width\":8},"
    "              {\"name\":\"lo\",\"lsb\":0,\"width\":8}]}],"
    " \"crc\":{\"field\":\"crc\",\"width\":16,\"poly\":\"0x1021\","
    "   \"init\":\"0xFFFF\",\"refin\":false,\"refout\":false,\"xorout\":0,"
    "   \"cover\":[\"length\",\"ident\",\"@payload\",\"counter\"]},"
    " \"length\":{\"field\":\"length\",\"counts\":\"frame\"},"
    " \"counter\":{\"field\":\"counter\",\"max_gap\":4,\"timeout_ms\":100}}";

/* The two lowercase hex digits at `s` as a byte. */
static unsigned char hex_pair(const char *s) {
    unsigned char out = 0;
    int i;
    for (i = 0; i < 2; i++) {
        char c = s[i];
        out = (unsigned char)(out << 4);
        out |= (unsigned char)(c >= 'a' ? c - 'a' + 10 : c - '0');
    }
    return out;
}

static int check_e2e_doors(void) {
    static const unsigned char body[] = {0xDE, 0xAD, 0xBE};
    unsigned char frame[16];
    char *doc = NULL;
    const char *at;
    size_t frame_len = 0;
    int rc;

    rc = wz_dissect_e2e_wrap(e2e_profile,
                             "{\"counter\":7,\"ident\":{\"hi\":1,\"lo\":2}}",
                             body, sizeof body, &doc);
    CHECK(rc == WZ_DISSECT_OK, "e2e_wrap rc=%d", rc);
    CHECK(doc != NULL, "OK came back with no string");
    CHECK(strstr(doc, "\"ok\":true") != NULL, "a valid frame was refused: %s",
          doc);
    /* Header: crc 2, length 1, counter 1, ident 2 = 6 bytes, then 3 body
     * bytes. The length counts the frame (9), and the ident is 0x0102 XOR
     * 0x00FF = 0x01FD on the wire. */
    CHECK(strstr(doc, "\"payload_offset\":6,\"payload_bytes\":3") != NULL,
          "unexpected extent: %s", doc);
    CHECK(strstr(doc, "\"length_field\":9") != NULL, "unexpected length: %s",
          doc);
    CHECK(strstr(doc, "{\"name\":\"ident\",\"offset\":4,\"bytes\":2,"
                      "\"raw\":509,\"value\":258,"
                      "\"parts\":[{\"name\":\"hi\",\"value\":1},"
                      "{\"name\":\"lo\",\"value\":2}]}") != NULL,
          "the xor must be applied after the parts are joined: %s", doc);
    CHECK(strstr(doc, "\"crc_fed\":[{\"item\":\"length\",\"bytes\":1,"
                      "\"hex\":\"09\"},{\"item\":\"ident\",\"bytes\":2,"
                      "\"hex\":\"01fd\"},{\"item\":\"@payload\",\"bytes\":3},"
                      "{\"item\":\"counter\",\"bytes\":1,\"hex\":\"07\"}]") !=
              NULL,
          "the CRC must be fed in the profile's order: %s", doc);
    CHECK(strstr(doc, "null") == NULL, "no key is ever null: %s", doc);

    /* Take the frame out of the document as the consumer would, and open it. */
    at = strstr(doc, "\"frame\":\"");
    CHECK(at != NULL, "no frame in the document: %s", doc);
    at += strlen("\"frame\":\"");
    while (at[frame_len * 2] != '"' && frame_len < sizeof frame) {
        frame[frame_len] = hex_pair(at + frame_len * 2);
        frame_len++;
    }
    CHECK(frame_len == 9, "the frame is %zu bytes", frame_len);
    wz_dissect_string_free(doc);

    doc = NULL;
    rc = wz_dissect_e2e_open(e2e_profile, frame, frame_len, &doc);
    CHECK(rc == WZ_DISSECT_OK, "e2e_open rc=%d", rc);
    CHECK(strstr(doc, "\"crc_ok\":true") != NULL, "the frame must verify: %s",
          doc);
    CHECK(strstr(doc, "\"length_field\":9,\"length_expected\":9,"
                      "\"length_matches_frame\":true") != NULL,
          "unexpected length facts: %s", doc);
    wz_dissect_string_free(doc);

    /* One flipped bit in the body is a CRC failure and not a length one. */
    frame[frame_len - 1] ^= 0x01;
    doc = NULL;
    rc = wz_dissect_e2e_open(e2e_profile, frame, frame_len, &doc);
    CHECK(rc == WZ_DISSECT_OK, "damaged frame rc=%d", rc);
    CHECK(strstr(doc, "\"crc_ok\":false") != NULL &&
              strstr(doc, "\"length_matches_frame\":true") != NULL,
          "damage must be a CRC fact only: %s", doc);
    wz_dissect_string_free(doc);

    /* (ABI 37) -- the header compared with the values a caller expects. The
     * frame above carries ident hi=1, lo=2 (the header is intact, the damage is
     * in the body), so an expectation of the right part is ok and one of the
     * wrong value is a DIFFERENCE, not a refusal: the call still answers OK and
     * the document is the open document with `expectation` last. */
    doc = NULL;
    rc = wz_dissect_e2e_open_expecting(e2e_profile, "{\"ident\":{\"lo\":2}}",
                                       frame, frame_len, &doc);
    CHECK(rc == WZ_DISSECT_OK, "e2e_open_expecting rc=%d", rc);
    CHECK(doc != NULL, "OK came back with no string");
    CHECK(strstr(doc, "\"revision\":3") != NULL, "e2e_open is at 3: %s", doc);
    CHECK(strstr(doc, "\"expectation\":{\"ok\":true,\"checked\":1,"
                      "\"differences\":[]}}") != NULL,
          "a matching part must be counted and not listed: %s", doc);
    wz_dissect_string_free(doc);

    doc = NULL;
    rc = wz_dissect_e2e_open_expecting(e2e_profile, "{\"ident\":{\"lo\":3}}",
                                       frame, frame_len, &doc);
    CHECK(rc == WZ_DISSECT_OK, "different value rc=%d", rc);
    CHECK(strstr(doc, "\"ok\":true,\"profile\"") != NULL,
          "a difference is not a refusal of the frame: %s", doc);
    CHECK(strstr(doc, "\"expectation\":{\"ok\":false,\"checked\":1,"
                      "\"differences\":[{\"field\":\"ident\",\"part\":\"lo\","
                      "\"expected\":3,\"found\":2}]}}") != NULL,
          "the difference must name the part, the value expected and found: %s",
          doc);
    CHECK(strstr(doc, "null") == NULL, "no key is ever null: %s", doc);
    wz_dissect_string_free(doc);

    /* The CRC has nothing to expect: crc_ok judges it. Refused, with the place
     * in the EXPECTED text. */
    doc = NULL;
    rc = wz_dissect_e2e_open_expecting(e2e_profile, "{\"crc\":1}", frame,
                                       frame_len, &doc);
    CHECK(rc == WZ_DISSECT_OK, "expected crc rc=%d", rc);
    CHECK(strstr(doc, "\"ok\":false") != NULL &&
              strstr(doc, "\"expected_path\":\"/crc\"") != NULL &&
              strstr(doc, "\"expectation\"") == NULL,
          "the CRC must be blamed at its path in the expected text: %s", doc);
    wz_dissect_string_free(doc);

    /* A caller bug is an error and no string. */
    doc = NULL;
    rc = wz_dissect_e2e_open_expecting(e2e_profile, NULL, frame, frame_len,
                                       &doc);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && doc == NULL,
          "a null expectation must be INVALID_ARG, rc=%d", rc);
    rc = wz_dissect_e2e_open_expecting(NULL, "{}", frame, frame_len, &doc);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && doc == NULL,
          "a null profile must be INVALID_ARG, rc=%d", rc);
    rc = wz_dissect_e2e_open_expecting(e2e_profile, "{}", NULL, 3, &doc);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && doc == NULL,
          "a null frame with a length must be INVALID_ARG, rc=%d", rc);
    rc = wz_dissect_e2e_open_expecting(e2e_profile, "{}", frame, frame_len,
                                       NULL);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG,
          "a null out must be INVALID_ARG, rc=%d", rc);

    /* A profile with no fields is refused at its root, by a path. */
    doc = NULL;
    rc = wz_dissect_e2e_open("{\"name\":\"x\"}", frame, frame_len, &doc);
    CHECK(rc == WZ_DISSECT_OK, "refused profile rc=%d", rc);
    CHECK(strstr(doc, "\"ok\":false") != NULL &&
              strstr(doc, "\"profile_path\":\"\"") != NULL &&
              strstr(doc, "\"message\":\"profile: ") != NULL,
          "a profile with no fields must be blamed at its root: %s", doc);
    CHECK(strstr(doc, "null") == NULL, "no key is ever null: %s", doc);
    wz_dissect_string_free(doc);

    /* A value that does not fit is refused, never truncated. */
    doc = NULL;
    rc = wz_dissect_e2e_wrap(e2e_profile,
                             "{\"counter\":7,\"ident\":{\"hi\":256,\"lo\":2}}",
                             body, sizeof body, &doc);
    CHECK(rc == WZ_DISSECT_OK, "overflowing value rc=%d", rc);
    CHECK(strstr(doc, "\"ok\":false") != NULL &&
              strstr(doc, "\"values_path\":\"/ident/hi\"") != NULL,
          "an overflowing part must be blamed at its path: %s", doc);
    wz_dissect_string_free(doc);

    /* An empty body may be a null pointer of length zero. */
    doc = NULL;
    rc = wz_dissect_e2e_wrap(e2e_profile,
                             "{\"counter\":7,\"ident\":{\"hi\":1,\"lo\":2}}",
                             NULL, 0, &doc);
    CHECK(rc == WZ_DISSECT_OK && doc != NULL &&
              strstr(doc, "\"payload_bytes\":0") != NULL,
          "an empty body: rc=%d", rc);
    wz_dissect_string_free(doc);

    /* (e2e_wrap revision 2) -- a body DESCRIBED in the values text instead of
     * supplied as bytes: no new symbol, an `@body` member. The protobuf the
     * writer builds for {"a":150} is 08 96 01 (the protobuf guide's own
     * example), so the frame is the one the bytes-in call builds from those
     * three bytes, and the document names the message. */
    {
        static const unsigned char guide[] = {0x08, 0x96, 0x01};
        static const char described[] =
            "{\"counter\":7,\"ident\":{\"hi\":1,\"lo\":2},"
            "\"@body\":{\"files\":[{\"name\":\"t.proto\","
            "\"text\":\"syntax = \\\"proto3\\\"; message T { int32 a = 1; }\"}],"
            "\"message\":\"T\",\"values\":{\"a\":150}}}";
        char *bytes_doc = NULL;
        const char *a;
        const char *b;
        size_t n = 0;

        rc = wz_dissect_e2e_wrap(
            e2e_profile, "{\"counter\":7,\"ident\":{\"hi\":1,\"lo\":2}}", guide,
            sizeof guide, &bytes_doc);
        CHECK(rc == WZ_DISSECT_OK && bytes_doc != NULL, "bytes-in rc=%d", rc);
        doc = NULL;
        rc = wz_dissect_e2e_wrap(e2e_profile, described, NULL, 0, &doc);
        CHECK(rc == WZ_DISSECT_OK && doc != NULL, "described body rc=%d", rc);
        CHECK(strstr(doc, "\"ok\":true") != NULL &&
                  strstr(doc, "\"body_message\":\"T\"") != NULL,
              "a described body must build and name its message: %s", doc);
        CHECK(strstr(bytes_doc, "body_message") == NULL,
              "a frame built from bytes has no body_message: %s", bytes_doc);
        a = strstr(bytes_doc, "\"frame\":\"");
        b = strstr(doc, "\"frame\":\"");
        CHECK(a != NULL && b != NULL, "no frame to compare");
        while (a[9 + n] != '"') {
            n++;
        }
        CHECK(strncmp(a, b, 9 + n + 1) == 0,
              "the described body must build the bytes-in frame:\n%s\n%s",
              bytes_doc, doc);

        /* (ABI 31) -- the frame opened with its body read by the schema, in one
         * call: the header's verdict and the body's field, typed, at its place
         * in the frame (the six header bytes, then 08 96 01). */
        {
            static const char schema[] =
                "{\"files\":[{\"name\":\"t.proto\","
                "\"text\":\"syntax = \\\"proto3\\\"; message T { int32 a = 1; }\"}],"
                "\"message\":\"T\"}";
            unsigned char built[16];
            size_t built_len = 0;
            char *read = NULL;

            b += strlen("\"frame\":\"");
            while (b[built_len * 2] != '"' && built_len < sizeof built) {
                built[built_len] = hex_pair(b + built_len * 2);
                built_len++;
            }
            CHECK(built_len == 9, "the described frame is %zu bytes", built_len);
            rc = wz_dissect_e2e_open_body(e2e_profile, schema, built, built_len,
                                          &read);
            CHECK(rc == WZ_DISSECT_OK && read != NULL, "open_body rc=%d", rc);
            CHECK(strstr(read, "\"crc_ok\":true") != NULL &&
                      strstr(read, "\"body_message\":\"T\"") != NULL &&
                      strstr(read,
                             "\"body\":{\"decoded\":true,\"fields\":["
                             "{\"number\":1,\"name\":\"a\",\"type\":\"int32\","
                             "\"offset\":6,\"bytes\":3,\"value\":150}]}}") != NULL,
                  "the body must read back as the value it was built from: %s",
                  read);
            CHECK(strstr(read, "null") == NULL, "no key is ever null: %s", read);
            wz_dissect_string_free(read);

            /* A description that is not one is a verdict about YOUR text. */
            read = NULL;
            rc = wz_dissect_e2e_open_body(e2e_profile, "[]", built, built_len,
                                          &read);
            CHECK(rc == WZ_DISSECT_OK && read != NULL &&
                      strstr(read, "\"ok\":false,\"stage\":\"body\","
                                   "\"body_path\":\"\"") != NULL,
                  "a refused description must be placed: rc=%d", rc);
            wz_dissect_string_free(read);

            /* Caller bugs are the argument error, with no string. */
            read = NULL;
            rc = wz_dissect_e2e_open_body(e2e_profile, NULL, built, built_len,
                                          &read);
            CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && read == NULL,
                  "open_body: a null description rc=%d", rc);
            rc = wz_dissect_e2e_open_body(e2e_profile, schema, NULL, 3, &read);
            CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && read == NULL,
                  "open_body: a null frame with a length rc=%d", rc);
        }
        wz_dissect_string_free(bytes_doc);
        wz_dissect_string_free(doc);

        /* Bytes as well as a description is a refusal, not a choice. */
        doc = NULL;
        rc = wz_dissect_e2e_wrap(e2e_profile, described, guide, sizeof guide,
                                 &doc);
        CHECK(rc == WZ_DISSECT_OK && doc != NULL &&
                  strstr(doc, "\"ok\":false,\"stage\":\"body\"") != NULL &&
                  strstr(doc, "\"frame\"") == NULL,
              "a body given twice must be refused: rc=%d", rc);
        wz_dissect_string_free(doc);

        /* The writer's refusal is a verdict with its own pointer, and no frame. */
        doc = NULL;
        rc = wz_dissect_e2e_wrap(
            e2e_profile,
            "{\"counter\":7,\"ident\":{\"hi\":1,\"lo\":2},"
            "\"@body\":{\"files\":[{\"name\":\"t.proto\","
            "\"text\":\"syntax = \\\"proto3\\\"; message T { int32 a = 1; }\"}],"
            "\"message\":\"T\",\"values\":{\"a\":\"x\"}}}",
            NULL, 0, &doc);
        CHECK(rc == WZ_DISSECT_OK && doc != NULL &&
                  strstr(doc, "\"stage\":\"body\",\"values_path\":"
                              "\"/@body/values/a\"") != NULL &&
                  strstr(doc, "\"field\":\"T.a\"") != NULL &&
                  strstr(doc, "\"frame\"") == NULL,
              "the writer's refusal must carry its diagnostic: rc=%d", rc);
        CHECK(strstr(doc, "null") == NULL, "no key is ever null: %s", doc);
        wz_dissect_string_free(doc);
    }

    /* A frame shorter than the header is a verdict. */
    doc = NULL;
    rc = wz_dissect_e2e_open(e2e_profile, frame, 5, &doc);
    CHECK(rc == WZ_DISSECT_OK && doc != NULL &&
              strstr(doc, "\"ok\":false") != NULL &&
              strstr(doc, "the frame is 5 bytes and the header alone is 6") !=
                  NULL,
          "a short frame: rc=%d", rc);
    wz_dissect_string_free(doc);

    /* Caller bugs are the argument error, with no string handed back. */
    doc = NULL;
    rc = wz_dissect_e2e_wrap(NULL, "{}", body, sizeof body, &doc);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && doc == NULL,
          "a null profile rc=%d", rc);
    rc = wz_dissect_e2e_wrap(e2e_profile, NULL, body, sizeof body, &doc);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && doc == NULL,
          "null values rc=%d", rc);
    rc = wz_dissect_e2e_wrap(e2e_profile, "{}", NULL, 3, &doc);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && doc == NULL,
          "a null body with a length rc=%d", rc);
    rc = wz_dissect_e2e_wrap(e2e_profile, "{}", body, sizeof body, NULL);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "a null out rc=%d", rc);
    rc = wz_dissect_e2e_open(NULL, frame, frame_len, &doc);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && doc == NULL,
          "open: a null profile rc=%d", rc);
    rc = wz_dissect_e2e_open(e2e_profile, NULL, 3, &doc);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && doc == NULL,
          "open: a null frame with a length rc=%d", rc);
    rc = wz_dissect_e2e_open(e2e_profile, frame, frame_len, NULL);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "open: a null out rc=%d", rc);
    rc = wz_dissect_e2e_open("{\"name\":\"\xff\"}", frame, frame_len, &doc);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && doc == NULL,
          "a profile that is not UTF-8 rc=%d", rc);
    return 0;
}

/* (ABI 30) -- A TRANSPORT MESSAGE BUILT FROM FIELDS, and a field of it replaced
 * using only the report.
 *
 * What the Rust tests hold is the mechanism (the independent oracle, the round
 * trip, every row replaced); what this holds is that a LINKING consumer can use
 * the door as the header says: build, take the unit and the body out of the
 * document, read the body back through the reading door, find a row in the
 * report and change that field without computing an offset. */
static int check_transport_build_door(void) {
    static const char frame[] =
        "{\"message\":\"frame\",\"reliable\":true,\"sn\":5,\"payload\":\"dead\"}";
    static const char opening[] =
        "{\"document\":{\"name\":\"transport_build\",\"revision\":2},"
        "\"ok\":true,\"prefix_bytes\":2,\"unit\":\"";
    unsigned char body[16];
    unsigned char unit[16];
    char *doc = NULL;
    char *json = NULL;
    const char *at;
    size_t body_len = 0;
    size_t unit_len = 0;
    unsigned offset = 0;
    unsigned width = 0;
    int rc;

    rc = wz_dissect_transport_build(frame, WZ_DISSECT_FRAMING_TCP_STREAM, &doc);
    CHECK(rc == WZ_DISSECT_OK, "transport_build rc=%d", rc);
    CHECK(doc != NULL, "OK came back with no string");
    CHECK(strncmp(doc, opening, sizeof opening - 1) == 0,
          "unexpected opening: %s", doc);

    /* The unit is the 16-bit little-endian length, then the body. */
    at = strstr(doc, "\"unit\":\"");
    CHECK(at != NULL, "no unit in the document: %s", doc);
    at += strlen("\"unit\":\"");
    while (at[unit_len * 2] != '"' && unit_len < sizeof unit) {
        unit[unit_len] = hex_pair(at + unit_len * 2);
        unit_len++;
    }
    at = strstr(doc, "\"body\":\"");
    CHECK(at != NULL, "no body in the document: %s", doc);
    at += strlen("\"body\":\"");
    while (at[body_len * 2] != '"' && body_len < sizeof body) {
        body[body_len] = hex_pair(at + body_len * 2);
        body_len++;
    }
    /* A header, a one-byte sequence number and the two payload bytes. */
    CHECK(body_len == 4 && unit_len == body_len + 2, "extent: body %zu unit %zu",
          body_len, unit_len);
    CHECK(unit[0] == body_len && unit[1] == 0 &&
              memcmp(unit + 2, body, body_len) == 0,
          "the unit must be the length prefix then the body");

    /* The reading door reads what was built, to the field that was given. */
    rc = wz_dissect_transport_message(body, body_len, 0, &json);
    CHECK(rc == WZ_DISSECT_OK, "reading the built body rc=%d", rc);
    CHECK(strstr(json, "{\"name\":\"sn\",\"start\":1,\"end\":2,"
                       "\"selector_path\":\"Frame.sn\",\"kind\":\"uint\","
                       "\"value\":5}") != NULL,
          "the built body must read back to sn 5: %s", json);
    wz_dissect_string_free(json);

    /* Find the sequence number in the REPORT, and replace it with a value of
     * the width the report gives: no offset is computed here. */
    at = strstr(doc, "{\"name\":\"sn\",\"kind\":\"sequence_number\",\"offset\":");
    CHECK(at != NULL, "no sn row in the report: %s", doc);
    CHECK(sscanf(at, "{\"name\":\"sn\",\"kind\":\"sequence_number\",\"offset\":%u,"
                     "\"width\":%u",
                 &offset, &width) == 2,
          "the sn row must give an offset and a width: %s", at);
    CHECK(width == 1 && strstr(at, "\"encoding\":\"vle\",\"value\":5,\"min\":0,"
                                   "\"max\":127") != NULL,
          "the row must say the sn is a one-byte VLE that 0..127 keeps: %s", at);
    body[offset] = 9;
    rc = wz_dissect_transport_message(body, body_len, 0, &json);
    CHECK(rc == WZ_DISSECT_OK, "reading the replaced body rc=%d", rc);
    CHECK(strstr(json, "\"name\":\"sn\",\"start\":1,\"end\":2,"
                       "\"selector_path\":\"Frame.sn\",\"kind\":\"uint\","
                       "\"value\":9}") != NULL &&
              strstr(json, "\"name\":\"payload\"") != NULL,
          "the replacement must change the sn and nothing else: %s", json);
    wz_dissect_string_free(json);
    wz_dissect_string_free(doc);

    /* A value that does not fit the ring named for it is refused at its key,
     * never truncated, and the refusal is a document and not an error. */
    doc = NULL;
    rc = wz_dissect_transport_build(
        "{\"message\":\"frame\",\"reliable\":true,\"sn\":300,"
        "\"sn_resolution\":\"8bit\"}",
        WZ_DISSECT_FRAMING_DATAGRAM, &doc);
    CHECK(rc == WZ_DISSECT_OK, "refused description rc=%d", rc);
    CHECK(strstr(doc, "\"ok\":false,\"description_path\":\"/sn\"") != NULL,
          "the refusal must name its key: %s", doc);
    wz_dissect_string_free(doc);

    /* A caller's bug is a code and no string. */
    doc = NULL;
    rc = wz_dissect_transport_build(frame, 3, &doc);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && doc == NULL,
          "an unnamed framing rc=%d", rc);
    rc = wz_dissect_transport_build(NULL, WZ_DISSECT_FRAMING_DATAGRAM, &doc);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && doc == NULL, "null text rc=%d", rc);
    rc = wz_dissect_transport_build(frame, WZ_DISSECT_FRAMING_DATAGRAM, NULL);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null out rc=%d", rc);
    return 0;
}

/* (ABI 32) -- the SAME report for a unit the consumer already holds.
 *
 * The unit is a captured Frame typed by hand (a 16-bit prefix, then R set,
 * sequence number 5, payload dead). What is held here is what a LINKING
 * consumer that mutates captured frames needs: the rows say where a field is
 * and what it is, a field changed from the report alone is read back changed
 * and nothing else is, the report is the build door's for the same message, a
 * lie about the length is a refusal that says so, and a caller's bug is a code
 * and no string. */
/* (ABI 56) -- THE REPORT REACHES INTO THE PROTECTED FRAME. A Frame carrying a
 * Put whose payload is a frame under `e2e_profile`, laid by hand: the CRC is
 * found by its row and made wrong from the row alone, and the open door says
 * the CRC fails and nothing else does. */
static int check_transport_layout_e2e_door(void) {
    static const unsigned char body[] = {0xDE, 0xAD, 0xBE};
    static const char crc_row[] =
        "{\"name\":\"carried[0].e2e.crc\",\"kind\":\"checksum\",\"offset\":";
    /* Frame (R, sn 5), Push naming `demo/e2e` whole, Put of 9 bytes. */
    unsigned char unit[32] = {0x25, 0x05, 0x3D, 0x00, 0x08, 'd', 'e', 'm', 'o',
                              '/',  'e',  '2',  'e',  0x01, 0x09};
    const size_t payload_at = 15;
    char *doc = NULL;
    const char *at;
    unsigned offset = 0;
    unsigned width = 0;
    size_t i;
    int rc;

    rc = wz_dissect_e2e_wrap(e2e_profile,
                             "{\"counter\":7,\"ident\":{\"hi\":1,\"lo\":2}}",
                             body, sizeof body, &doc);
    CHECK(rc == WZ_DISSECT_OK && doc != NULL, "e2e_wrap rc=%d", rc);
    at = strstr(doc, "\"frame\":\"");
    CHECK(at != NULL, "no frame in the document: %s", doc);
    at += strlen("\"frame\":\"");
    for (i = 0; i < 9; i++) {
        unit[payload_at + i] = hex_pair(at + i * 2);
    }
    wz_dissect_string_free(doc);

    doc = NULL;
    rc = wz_dissect_transport_layout_e2e(unit, payload_at + 9,
                                         WZ_DISSECT_FRAMING_DATAGRAM, NULL,
                                         e2e_profile, &doc);
    CHECK(rc == WZ_DISSECT_OK && doc != NULL, "transport_layout_e2e rc=%d", rc);
    CHECK(strncmp(doc,
                  "{\"document\":{\"name\":\"transport_layout\",\"revision\":2},"
                  "\"ok\":true,",
                  strlen("{\"document\":{\"name\":\"transport_layout\","
                         "\"revision\":2},\"ok\":true,")) == 0,
          "unexpected opening: %s", doc);
    CHECK(strstr(doc, "{\"name\":\"carried[0].e2e\",\"kind\":\"other\","
                      "\"offset\":15,\"width\":9,") != NULL,
          "the frame row must place the payload: %s", doc);
    at = strstr(doc, crc_row);
    CHECK(at != NULL, "no checksum row in the report: %s", doc);
    CHECK(sscanf(at + strlen(crc_row), "%u,\"width\":%u", &offset, &width) == 2,
          "the checksum row must give an offset and a width: %s", at);
    CHECK(offset == payload_at && width == 2 &&
              strstr(at, "\"encoding\":\"big_endian\"") != NULL,
          "the CRC is the frame's first two bytes, big-endian: %s", at);
    CHECK(strstr(doc, "\"name\":\"carried[0].e2e.counter\",\"kind\":"
                      "\"sequence_number\"") != NULL &&
              strstr(doc, "\"covered_by\":\"carried[0].e2e.crc\"") != NULL,
          "the counter is a sequence number the CRC covers: %s", doc);
    wz_dissect_string_free(doc);

    /* Make the checksum wrong by its row alone. */
    unit[offset] ^= 0x01;
    doc = NULL;
    rc = wz_dissect_e2e_open(e2e_profile, unit + payload_at, 9, &doc);
    CHECK(rc == WZ_DISSECT_OK, "e2e_open rc=%d", rc);
    CHECK(strstr(doc, "\"crc_ok\":false") != NULL &&
              strstr(doc, "\"length_matches_frame\":true") != NULL,
          "a wrong checksum fails the CRC and nothing else: %s", doc);
    wz_dissect_string_free(doc);

    /* A profile that does not read is a refusal at its place; a null one is a
     * caller's bug. */
    doc = NULL;
    rc = wz_dissect_transport_layout_e2e(unit, payload_at + 9,
                                         WZ_DISSECT_FRAMING_DATAGRAM, NULL, "{",
                                         &doc);
    CHECK(rc == WZ_DISSECT_OK && strstr(doc, "\"ok\":false,\"profile_offset\":") != NULL,
          "a profile that is not JSON is refused at a byte: rc=%d %s", rc,
          doc ? doc : "(null)");
    wz_dissect_string_free(doc);
    doc = NULL;
    rc = wz_dissect_transport_layout_e2e(unit, payload_at + 9,
                                         WZ_DISSECT_FRAMING_DATAGRAM, NULL, NULL,
                                         &doc);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && doc == NULL,
          "a null profile rc=%d", rc);
    return 0;
}

static int check_transport_layout_door(void) {
    static const unsigned char captured[6] = {0x04, 0x00, 0x25, 0x05, 0xDE, 0xAD};
    static const char opening[] =
        "{\"document\":{\"name\":\"transport_layout\",\"revision\":2},"
        "\"ok\":true,\"prefix_bytes\":2,\"body_bytes\":4,\"layout\":["
        "{\"name\":\"unit_length\",\"kind\":\"length\",\"offset\":0,\"width\":2,"
        "\"relative_to\":\"unit\",\"encoding\":\"fixed\",\"value\":4,";
    static const char description[] =
        "{\"message\":\"frame\",\"reliable\":true,\"sn\":5,\"payload\":\"dead\"}";
    unsigned char unit[6];
    char *doc = NULL;
    char *built = NULL;
    char *json = NULL;
    const char *at;
    unsigned offset = 0;
    unsigned width = 0;
    int rc;

    memcpy(unit, captured, sizeof unit);
    rc = wz_dissect_transport_layout(unit, sizeof unit,
                                     WZ_DISSECT_FRAMING_TCP_STREAM, NULL, &doc);
    CHECK(rc == WZ_DISSECT_OK, "transport_layout rc=%d", rc);
    CHECK(doc != NULL, "OK came back with no string");
    CHECK(strncmp(doc, opening, sizeof opening - 1) == 0,
          "unexpected opening: %s", doc);

    /* The report is the build door's, row for row: the text from `"layout"` to
     * the end is the same for the same message and framing. */
    rc = wz_dissect_transport_build(description, WZ_DISSECT_FRAMING_TCP_STREAM,
                                    &built);
    CHECK(rc == WZ_DISSECT_OK, "transport_build rc=%d", rc);
    at = strstr(doc, "\"layout\":[");
    CHECK(at != NULL, "no layout in the document: %s", doc);
    CHECK(strstr(built, at) != NULL && strcmp(strstr(built, "\"layout\":["), at) == 0,
          "the two doors must report the same rows:\n%s\n%s", doc, built);
    wz_dissect_string_free(built);

    /* Find the sequence number in the REPORT, and replace it with a value of
     * the width the report gives. The offset is relative to the body, and the
     * body is behind the prefix: no position is computed here. */
    at = strstr(doc, "{\"name\":\"sn\",\"kind\":\"sequence_number\",\"offset\":");
    CHECK(at != NULL, "no sn row in the report: %s", doc);
    CHECK(sscanf(at, "{\"name\":\"sn\",\"kind\":\"sequence_number\",\"offset\":%u,"
                     "\"width\":%u",
                 &offset, &width) == 2,
          "the sn row must give an offset and a width: %s", at);
    CHECK(width == 1 && strstr(at, "\"encoding\":\"vle\",\"value\":5,\"min\":0,"
                                   "\"max\":127,\"bit_mask\":null,\"carrier\":null,"
                                   "\"stored\":null,\"measures\":null,"
                                   "\"ring_max\":null") != NULL,
          "the row must say the sn is a one-byte VLE that 0..127 keeps: %s", at);
    wz_dissect_string_free(doc);
    unit[2 + offset] = 9;
    doc = NULL;
    rc = wz_dissect_transport_layout(unit, sizeof unit,
                                     WZ_DISSECT_FRAMING_TCP_STREAM, "16bit", &doc);
    CHECK(rc == WZ_DISSECT_OK, "mutated unit rc=%d", rc);
    at = strstr(doc, "{\"name\":\"sn\",\"kind\":\"sequence_number\"");
    CHECK(at != NULL && strstr(at, "\"value\":9,\"min\":0,\"max\":127") != NULL &&
              strstr(at, "\"ring_max\":16383,\"ring_max_width\":2") != NULL,
          "the replaced unit must report sn 9 on the named ring: %s", doc);
    wz_dissect_string_free(doc);
    /* The reading door agrees: only the sequence number changed. */
    rc = wz_dissect_transport_message(unit + 2, sizeof unit - 2, 0, &json);
    CHECK(rc == WZ_DISSECT_OK, "reading the mutated body rc=%d", rc);
    CHECK(strstr(json, "\"name\":\"sn\",\"start\":1,\"end\":2,"
                       "\"selector_path\":\"Frame.sn\",\"kind\":\"uint\","
                       "\"value\":9}") != NULL &&
              strstr(json, "\"name\":\"payload\"") != NULL,
          "the replacement must change the sn and nothing else: %s", json);
    wz_dissect_string_free(json);

    /* A length that no longer matches is a REFUSAL, a value and not a code:
     * the report says `unit_length` measures the body, and would be lying. */
    unit[0] = 5;
    doc = NULL;
    rc = wz_dissect_transport_layout(unit, sizeof unit,
                                     WZ_DISSECT_FRAMING_TCP_STREAM, NULL, &doc);
    CHECK(rc == WZ_DISSECT_OK, "a lying prefix is answered, rc=%d", rc);
    CHECK(strstr(doc, "\"ok\":false,\"reason\":\"") != NULL &&
              strstr(doc, "announces 5 bytes and 4 follow it") != NULL &&
              strstr(doc, "\"layout\"") == NULL,
          "the refusal must say what the prefix and the bytes disagree about: %s",
          doc);
    wz_dissect_string_free(doc);

    /* Bytes cut inside a field, and a message the report does not cover. */
    doc = NULL;
    /* The Frame's header byte alone: its sequence number is missing. */
    rc = wz_dissect_transport_layout(captured + 2, 1,
                                     WZ_DISSECT_FRAMING_DATAGRAM, NULL, &doc);
    CHECK(rc == WZ_DISSECT_OK &&
              strstr(doc, "\"ok\":false,\"reason\":\"") != NULL &&
              strstr(doc, "\"layout\"") == NULL,
          "a cut message is a refusal: rc=%d %s", rc, doc ? doc : "(null)");
    wz_dissect_string_free(doc);
    {
        static const unsigned char join[8] = {0x07, 0, 0, 0, 0, 0, 0, 0};
        doc = NULL;
        rc = wz_dissect_transport_layout(join, sizeof join,
                                         WZ_DISSECT_FRAMING_DATAGRAM, NULL, &doc);
        CHECK(rc == WZ_DISSECT_OK && strstr(doc, "\"ok\":false") != NULL &&
                  strstr(doc, "`Join`") != NULL,
              "a Join is refused by name: rc=%d %s", rc, doc ? doc : "(null)");
        wz_dissect_string_free(doc);
    }

    /* A caller's bug is a code and no string. */
    doc = NULL;
    rc = wz_dissect_transport_layout(captured, sizeof captured, 3, NULL, &doc);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && doc == NULL,
          "an unnamed framing rc=%d", rc);
    rc = wz_dissect_transport_layout(captured, sizeof captured,
                                     WZ_DISSECT_FRAMING_TCP_STREAM, "7bit", &doc);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && doc == NULL,
          "an unknown ring rc=%d", rc);
    rc = wz_dissect_transport_layout(NULL, 3, WZ_DISSECT_FRAMING_DATAGRAM, NULL,
                                     &doc);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && doc == NULL,
          "null bytes with a length rc=%d", rc);
    rc = wz_dissect_transport_layout(captured, sizeof captured,
                                     WZ_DISSECT_FRAMING_TCP_STREAM, NULL, NULL);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null out rc=%d", rc);
    rc = wz_dissect_transport_layout(NULL, 0, WZ_DISSECT_FRAMING_DATAGRAM, NULL,
                                     &doc);
    CHECK(rc == WZ_DISSECT_OK && strstr(doc, "\"ok\":false") != NULL,
          "no bytes at all is a refusal: rc=%d", rc);
    wz_dissect_string_free(doc);
    return 0;
}

/* (ABI 33) -- the capture read as sessions, from a container and from a
 * handle.
 *
 * What this asserts is that the two halves write the SAME document for the
 * same frames at the same instants, byte for byte, and that the row says what a
 * consumer maps: a flow joined after its handshake names no node (the cells are
 * null and each is named under `unstated` with its reason), counts every
 * message and every payload byte, and dates itself from the packets' own
 * instants. A document whose cells depended on the retained list would differ
 * between a ceiling and none; that is held in Rust, where the ceiling is a
 * parameter of the fixture. */
static int check_session_table_doors(void) {
    static const char opening[] =
        "{\"document\":{\"name\":\"session_table\",\"revision\":19},\"ok\":true,"
        "\"sessions\":[{\"initiator\":null,\"acceptor\":null,\"link\":\"udp\","
        "\"phase\":\"unseen\",\"encrypted\":\"clear\","
        "\"first_seen_ts_ns\":1000000,\"last_seen_ts_ns\":3000000,"
        "\"frames\":3,\"bytes\":3,\"zenoh\":\"undecided\","
        "\"announced_version\":\"none\","
        "\"zenoh_evidence\":{\"log2_lr_millibits\":362,"
        "\"log2_lr_no_millibits\":13696,"
        "\"yes_at_millibits\":20000,\"no_at_millibits\":-20000,\"model\":7,"
        "\"crossed_at_packet\":null,"
        "\"log2_lr_max_millibits\":363,\"log2_lr_min_millibits\":-2,"
        "\"log2_lr_no_max_millibits\":13696,\"log2_lr_no_min_millibits\":0,"
        "\"checks\":[{\"check\":\"unit_reading\",\"strength\":\"unit\","
        "\"confirmed\":3,\"violated\":0,\"millibits\":365,\"no_millibits\":12155,"
        "\"q_basis\":\"measured\",\"eps_basis\":\"measured\"},"
        "{\"check\":\"wire_front\",\"strength\":\"header\","
        "\"confirmed\":3,\"violated\":0,\"millibits\":-3,\"no_millibits\":1541,"
        "\"q_basis\":\"measured\",\"eps_basis\":\"derived\"}]},"
        "\"unit_readings\":{\"explained\":{\"units\":3,\"bytes\":3},"
        "\"residual\":{\"units\":0,\"bytes\":0},"
        "\"undecoded\":{\"units\":0,\"bytes\":0}},"
        "\"unstated\":[{\"cell\":\"initiator\",\"reason\":\"not_in_capture\"},"
        "{\"cell\":\"acceptor\",\"reason\":\"not_in_capture\"}],\"flows\":[";
    static const unsigned char junk[] = "not a capture, and not close to one";
    wz_dissect_live *h = NULL;
    unsigned char frame[64];
    unsigned char file[24 + 3 * (16 + 64)];
    char *from_file = NULL;
    char *from_live = NULL;
    char *doc = NULL;
    size_t frame_len;
    size_t file_len;
    size_t i;
    int rc;

    frame_len = udp_keepalive_frame(frame);
    file_len = pcap_of_frames(file, frame, frame_len, 3);

    rc = wz_dissect_pcap_session_table(file, file_len, WZ_DISSECT_LIMITS_NONE,
                                       &from_file);
    CHECK(rc == WZ_DISSECT_OK, "pcap_session_table rc=%d", rc);
    CHECK(from_file != NULL, "OK came back with no string");
    CHECK(strncmp(from_file, opening, sizeof opening - 1) == 0,
          "unexpected opening: %s", from_file);
    CHECK(strstr(from_file, "\"excluded\":[{\"why\":\"multicast_group\","
                            "\"count\":0},{\"why\":\"scouting_only\","
                            "\"count\":0}]") != NULL,
          "both exclusions are always named: %s", from_file);
    /* A UDP flow numbers no bytes: its stream anomalies are null, and its own
     * `unstated` says why. It is clear, so it has nothing to decrypt: its two
     * decryption cells are null and named `not_encrypted` (session_table
     * revision 13). Nothing was evicted, and that is stated too. */
    CHECK(strstr(from_file, "\"encrypted\":\"clear\",\"decryption\":null,"
                            "\"key_source\":null,\"bytes\":") != NULL,
          "a clear flow states no decryption: %s", from_file);
    /* A flow read off addresses has its halves by its endpoints (session_table
     * revision 15); only the serial line says anything else. */
    CHECK(strstr(from_file, "\"direction_basis\":\"endpoints\","
                            "\"stream_anomalies\":") != NULL,
          "a udp flow's halves are its endpoints: %s", from_file);
    CHECK(strstr(from_file, "\"stream_anomalies\":null,\"unstated\":"
                            "[{\"cell\":\"decryption\","
                            "\"reason\":\"not_encrypted\"},"
                            "{\"cell\":\"key_source\","
                            "\"reason\":\"not_encrypted\"},"
                            "{\"cell\":\"stream_anomalies\","
                            "\"reason\":\"no_sequence\"}]") != NULL,
          "a udp flow states no stream anomalies: %s", from_file);
    CHECK(strstr(from_file, "\"evicted_stream_anomalies\":{\"retransmits\":0,"
                            "\"out_of_order\":0,\"partial_overlaps\":0}") != NULL,
          "the evicted share is stated: %s", from_file);

    /* THE HANDLE'S HALF, fed the same three frames at the same instants. */
    rc = wz_dissect_live_open(WZ_DISSECT_LIMITS_NONE, &h);
    CHECK(rc == WZ_DISSECT_OK, "session table handle rc=%d", rc);
    for (i = 0; i < 3; i++) {
        rc = wz_dissect_live_push(h, 1 /* ETHERNET */,
                                  (uint64_t)(i + 1) * 1000000u, frame, frame_len);
        CHECK(rc == WZ_DISSECT_OK, "session table push %zu rc=%d", i, rc);
    }
    rc = wz_dissect_live_session_table(h, &from_live);
    CHECK(rc == WZ_DISSECT_OK, "live_session_table rc=%d", rc);
    CHECK(from_live != NULL && strcmp(from_file, from_live) == 0,
          "the two halves must write one document:\n%s\n%s", from_file,
          from_live ? from_live : "(null)");
    wz_dissect_string_free(from_live);

    /* (ABI 69) -- THE ROWS SINCE A CURSOR. From 0 the whole table, each row
     * behind its row_id and change_seq; from the cursor it hands back, no row,
     * since nothing moved. */
    {
        char *since = NULL;
        const char *through_at;
        unsigned long long through;
        rc = wz_dissect_live_session_table_since(h, 0, &since);
        CHECK(rc == WZ_DISSECT_OK && since != NULL, "session_table_since rc=%d", rc);
        CHECK(strncmp(since,
                      "{\"document\":{\"name\":\"session_table\",\"revision\":19},"
                      "\"ok\":true,\"window\":{\"after_seq\":0,\"through_seq\":",
                      strlen("{\"document\":{\"name\":\"session_table\",\"revision\":19},"
                             "\"ok\":true,\"window\":{\"after_seq\":0,\"through_seq\":")) == 0,
              "the since document opens with its window: %s", since);
        CHECK(strstr(since, "\"whole\":true},\"sessions\":[{\"row_id\":1,\"change_seq\":1,"
                            "\"initiator\":null,") != NULL,
              "a cursor of 0 is the whole table, each row numbered: %s", since);
        through_at = strstr(since, "\"through_seq\":");
        through = through_at ? strtoull(through_at + strlen("\"through_seq\":"), NULL, 10) : 0;
        CHECK(through > 0, "a table with a row moves the cursor: %s", since);
        wz_dissect_string_free(since);
        since = NULL;
        rc = wz_dissect_live_session_table_since(h, (uint64_t)through, &since);
        CHECK(rc == WZ_DISSECT_OK && since != NULL &&
                  strstr(since, "\"whole\":false},\"sessions\":[],\"gone\":[],") != NULL,
              "nothing moved after the cursor: %s", since ? since : "(null)");
        wz_dissect_string_free(since);
        since = NULL;
        rc = wz_dissect_live_session_table_since(NULL, 0, &since);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && since == NULL, "null since handle rc=%d", rc);
        rc = wz_dissect_live_session_table_since(h, 0, NULL);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null since out rc=%d", rc);
    }
    wz_dissect_string_free(from_file);

    /* A bad container is a REFUSAL, a document and not an error code. */
    rc = wz_dissect_pcap_session_table(junk, sizeof junk - 1,
                                       WZ_DISSECT_LIMITS_NONE, &doc);
    CHECK(rc == WZ_DISSECT_OK, "junk rc=%d", rc);
    CHECK(strstr(doc, "\"ok\":false,\"refusal\":\"not_a_capture\"") != NULL,
          "junk must be refused by name: %s", doc);
    wz_dissect_string_free(doc);
    doc = NULL;
    rc = wz_dissect_pcap_session_table(file, file_len - 5,
                                       WZ_DISSECT_LIMITS_NONE, &doc);
    CHECK(rc == WZ_DISSECT_OK, "truncated rc=%d", rc);
    CHECK(strstr(doc, "\"ok\":false,\"refusal\":\"truncated\"") != NULL,
          "a container cut inside a record is `truncated`: %s", doc);
    wz_dissect_string_free(doc);

    /* A caller's bug is a code and no string. */
    doc = NULL;
    rc = wz_dissect_pcap_session_table(file, file_len, 9, &doc);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && doc == NULL, "unknown preset rc=%d", rc);
    rc = wz_dissect_pcap_session_table(NULL, file_len, WZ_DISSECT_LIMITS_NONE, &doc);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && doc == NULL, "null bytes rc=%d", rc);
    rc = wz_dissect_pcap_session_table(file, file_len, WZ_DISSECT_LIMITS_NONE, NULL);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null out rc=%d", rc);
    rc = wz_dissect_live_session_table(NULL, &doc);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && doc == NULL, "null handle rc=%d", rc);
    rc = wz_dissect_live_session_table(h, NULL);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null live out rc=%d", rc);

    /* (ABI 57) -- the keyed doors. With no key log they answer what the older
     * doors answer; a length with no bytes is a caller's bug. */
    {
        static const unsigned char not_keys[] = "not a key log";
        char *older = NULL;
        char *keyed = NULL;
        size_t named = 99;

        rc = wz_dissect_pcap_session_table(file, file_len, WZ_DISSECT_LIMITS_NONE,
                                           &older);
        CHECK(rc == WZ_DISSECT_OK, "session table again rc=%d", rc);
        rc = wz_dissect_pcap_session_table_keyed(file, file_len,
                                                 WZ_DISSECT_LIMITS_NONE, NULL, 0,
                                                 &keyed);
        CHECK(rc == WZ_DISSECT_OK && keyed != NULL, "keyed session table rc=%d", rc);
        CHECK(strcmp(older, keyed) == 0,
              "no key log answers what the older door answers:\n%s\n%s", older,
              keyed);
        wz_dissect_string_free(keyed);
        wz_dissect_string_free(older);
        older = NULL;
        keyed = NULL;

        rc = wz_dissect_pcap_summary(file, file_len, &older);
        CHECK(rc == WZ_DISSECT_OK, "summary rc=%d", rc);
        rc = wz_dissect_pcap_summary_keyed(file, file_len, WZ_DISSECT_LIMITS_NONE,
                                           NULL, 0, &keyed);
        CHECK(rc == WZ_DISSECT_OK && keyed != NULL, "keyed summary rc=%d", rc);
        CHECK(strcmp(older, keyed) == 0,
              "no key log answers what the older summary answers:\n%s\n%s",
              older, keyed);
        wz_dissect_string_free(keyed);
        wz_dissect_string_free(older);
        keyed = NULL;

        rc = wz_dissect_pcap_session_table_keyed(file, file_len,
                                                 WZ_DISSECT_LIMITS_NONE, NULL, 3,
                                                 &keyed);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && keyed == NULL,
              "a length with no key bytes rc=%d", rc);
        rc = wz_dissect_pcap_summary_keyed(file, file_len, 9, NULL, 0, &keyed);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && keyed == NULL,
              "unknown preset on the keyed summary rc=%d", rc);

        rc = wz_dissect_live_add_keylog(h, not_keys, sizeof not_keys - 1, &named);
        CHECK(rc == WZ_DISSECT_OK && named == 0,
              "text naming no connection is an answer of zero: rc=%d named=%zu",
              rc, named);
        rc = wz_dissect_live_add_keylog(h, not_keys, sizeof not_keys - 1, NULL);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null connections rc=%d", rc);
        rc = wz_dissect_live_add_keylog(NULL, not_keys, sizeof not_keys - 1, &named);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null handle add_keylog rc=%d", rc);
        rc = wz_dissect_live_add_keylog(h, NULL, 4, &named);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null key bytes with a length rc=%d", rc);
    }

    /* (session_table revision 13) -- what the pass made of a TLS flow, read
     * off its flow object. One segment carries a ClientHello and two
     * protected records. With no key anywhere the flow reads `no_keys` and
     * has no source; with a key log naming only another connection it reads
     * `no_matching_key`. Opening a record needs a cipher this file does not
     * carry, so the `opened` words are held in Rust, against records rustls
     * sealed. */
    {
        static const char other_keys[] =
            "CLIENT_TRAFFIC_SECRET_0 "
            "3333333333333333333333333333333333333333333333333333333333333333 "
            "000102030405060708090a0b0c0d0e0f"
            "101112131415161718191a1b1c1d1e1f\n";
        unsigned char tls[5 + 4 + 48 + 2 * (5 + 24)];
        unsigned char tls_frame[34 + 20 + sizeof tls];
        unsigned char tls_file[24 + 16 + sizeof tls_frame];
        char *unread = NULL;
        char *unmatched = NULL;
        size_t at = 0;
        size_t tls_frame_len;
        size_t tls_file_len;
        int r;

        tls[at++] = 0x16; /* handshake */
        tls[at++] = 0x03;
        tls[at++] = 0x01;
        tls[at++] = 0x00;
        tls[at++] = 4 + 48;
        tls[at++] = 0x01; /* ClientHello */
        tls[at++] = 0x00;
        tls[at++] = 0x00;
        tls[at++] = 48;
        tls[at++] = 0x03; /* legacy_version */
        tls[at++] = 0x03;
        memset(tls + at, 0x5a, 32); /* the random */
        at += 32;
        memset(tls + at, 0, 48 - 2 - 32);
        at += 48 - 2 - 32;
        for (r = 0; r < 2; r++) {
            tls[at++] = 0x17; /* application_data */
            tls[at++] = 0x03;
            tls[at++] = 0x03;
            tls[at++] = 0x00;
            tls[at++] = 24;
            memset(tls + at, 0xab, 24);
            at += 24;
        }
        tls_frame_len = tcp_frame_with(tls_frame, 1000, tls, at);
        tls_file_len = pcap_of_frames(tls_file, tls_frame, tls_frame_len, 1);

        rc = wz_dissect_pcap_session_table(tls_file, tls_file_len,
                                           WZ_DISSECT_LIMITS_NONE, &unread);
        CHECK(rc == WZ_DISSECT_OK && unread != NULL, "tls session table rc=%d", rc);
        CHECK(strstr(unread, "\"encrypted\":\"encrypted_unreadable\","
                             "\"decryption\":\"no_keys\",\"key_source\":null,"
                             "\"bytes\":") != NULL,
              "a TLS flow no key reached reads no_keys: %s", unread);
        CHECK(strstr(unread, "{\"cell\":\"key_source\","
                             "\"reason\":\"not_opened\"}") != NULL,
              "and names why it has no source: %s", unread);
        wz_dissect_string_free(unread);

        rc = wz_dissect_pcap_session_table_keyed(
            tls_file, tls_file_len, WZ_DISSECT_LIMITS_NONE,
            (const unsigned char *)other_keys, sizeof other_keys - 1, &unmatched);
        CHECK(rc == WZ_DISSECT_OK && unmatched != NULL,
              "keyed tls session table rc=%d", rc);
        CHECK(strstr(unmatched, "\"decryption\":\"no_matching_key\","
                                "\"key_source\":null,") != NULL,
              "keys for another connection read no_matching_key: %s", unmatched);
        wz_dissect_string_free(unmatched);
    }
    wz_dissect_live_close(h);
    return 0;
}

/* (ABI 27) -- ONE message, read in the light of its session's context.
 *
 * The messages are the smallest complete ones of two network MIDs, laid out
 * byte by byte from the wire layout: a ResponseFinal is a header and a VLE
 * request id, a Push is a header, a keyexpr id and a Put body that is a header
 * and an empty payload. The context text is what a consumer copies out of a
 * flow of the field document. */
static int check_message_in_door(void) {
    static const unsigned char response_final[2] = {0x1A, 0x07};
    static const unsigned char push[4] = {0x1D, 0x00, 0x01, 0x00};
    static const unsigned char keepalive[1] = {0x04};
    static const unsigned char two_messages[3] = {0x1A, 0x07, 0xEE};
    static const char lean[] =
        "{\"phase\":\"closed\",\"negotiated\":true,\"lowlatency\":true,"
        "\"compression\":false,\"qos\":false,\"patch\":1,\"sn_mask\":268435455,"
        "\"batch_size\":256,\"version\":9}";
    char *json = NULL;
    int rc;

    /* The context turns a bare network message into the message it is. */
    rc = wz_dissect_transport_message_in(lean, response_final,
                                         sizeof response_final, 0, &json);
    CHECK(rc == WZ_DISSECT_OK && json != NULL, "lean ResponseFinal rc=%d", rc);
    CHECK(strstr(json, "\"name\":\"ResponseFinal\"") != NULL &&
              strstr(json, "\"name\":\"request_id\",\"start\":1,\"end\":2,"
                           "\"selector_path\":\"ResponseFinal.request_id\","
                           "\"kind\":\"uint\",\"value\":7") != NULL,
          "a lowlatency ResponseFinal must be read in full: %s", json);
    wz_dissect_string_free(json);

    json = NULL;
    rc = wz_dissect_transport_message_in(lean, push, sizeof push, 0, &json);
    CHECK(rc == WZ_DISSECT_OK && json != NULL, "lean Push rc=%d", rc);
    CHECK(strstr(json, "\"name\":\"Push\"") != NULL &&
              strstr(json, "\"name\":\"put\"") != NULL,
          "a lowlatency Push must carry its put: %s", json);
    wz_dissect_string_free(json);

    /* The same bytes through the door with no session are the gap this door
     * closes, and they stay so: that door is unchanged. */
    json = NULL;
    rc = wz_dissect_transport_message(push, sizeof push, 0, &json);
    CHECK(rc == WZ_DISSECT_OK && strstr(json, "\"name\":\"Unknown\"") != NULL,
          "the context-free door reads a bare Push as Unknown: rc=%d", rc);
    wz_dissect_string_free(json);

    /* A capability nobody agreed is not assumed: lowlatency false, null, or
     * not negotiated reads exactly as the context-free door does. */
    {
        static const char *const unknown[] = {
            "{\"negotiated\":true,\"lowlatency\":false}",
            "{\"negotiated\":true,\"lowlatency\":null}",
            "{\"negotiated\":false,\"lowlatency\":null}",
            "{\"negotiated\":false,\"lowlatency\":true}",
        };
        size_t i;
        for (i = 0; i < sizeof unknown / sizeof unknown[0]; i++) {
            char *blind = NULL;
            json = NULL;
            rc = wz_dissect_transport_message_in(unknown[i], push, sizeof push,
                                                 0, &json);
            CHECK(rc == WZ_DISSECT_OK, "context %s rc=%d", unknown[i], rc);
            rc = wz_dissect_transport_message(push, sizeof push, 0, &blind);
            CHECK(rc == WZ_DISSECT_OK && strcmp(json, blind) == 0,
                  "context %s must read as the context-free door: %s vs %s",
                  unknown[i], json, blind);
            wz_dissect_string_free(json);
            wz_dissect_string_free(blind);
        }
    }

    /* The messages that carry no network header read the same from the same
     * context, so one context serves a whole flow. */
    json = NULL;
    rc = wz_dissect_transport_message_in(lean, keepalive, sizeof keepalive, 0,
                                         &json);
    CHECK(rc == WZ_DISSECT_OK && strstr(json, "\"name\":\"KeepAlive\"") != NULL,
          "a KeepAlive reads from the lowlatency context too: rc=%d", rc);
    wz_dissect_string_free(json);

    /* Spans are in `base`'s coordinate. */
    json = NULL;
    rc = wz_dissect_transport_message_in(lean, response_final,
                                         sizeof response_final, 1000, &json);
    CHECK(rc == WZ_DISSECT_OK &&
              strstr(json, "\"name\":\"ResponseFinal\",\"start\":1000,"
                           "\"end\":1002") != NULL,
          "spans must follow base: rc=%d", rc);
    wz_dissect_string_free(json);

    /* Bytes that are not one message do not decode, and hand back no string. */
    json = NULL;
    rc = wz_dissect_transport_message_in(lean, two_messages,
                                         sizeof two_messages, 0, &json);
    CHECK(rc == WZ_DISSECT_ERR_DECODE && json == NULL,
          "a network message with a tail rc=%d", rc);
    rc = wz_dissect_transport_message_in(lean, response_final, 0, 0, &json);
    CHECK(rc == WZ_DISSECT_ERR_DECODE && json == NULL, "empty bytes rc=%d", rc);

    /* A context that is not the object the field document writes is the
     * caller's bug: the argument error, with no string handed back. */
    {
        static const char *const bad[] = {
            "",
            "not json",
            "[]",
            "{}",
            "{\"negotiated\":true}",
            "{\"lowlatency\":true}",
            "{\"negotiated\":\"yes\",\"lowlatency\":true}",
            "{\"negotiated\":true,\"lowlatency\":1}",
        };
        size_t i;
        for (i = 0; i < sizeof bad / sizeof bad[0]; i++) {
            json = NULL;
            rc = wz_dissect_transport_message_in(bad[i], push, sizeof push, 0,
                                                 &json);
            CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && json == NULL,
                  "context %s rc=%d", bad[i], rc);
        }
    }

    /* Nulls are refused before anything is dereferenced. */
    rc = wz_dissect_transport_message_in(NULL, push, sizeof push, 0, &json);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null context rc=%d", rc);
    rc = wz_dissect_transport_message_in(lean, NULL, 0, 0, &json);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null bytes rc=%d", rc);
    rc = wz_dissect_transport_message_in(lean, push, sizeof push, 0, NULL);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null out rc=%d", rc);
    return 0;
}

/* (ABI 50, open-debt item 924) -- the records and the message bytes a handle
 * reads through `lent_door` over `lent`, against what one HANDED `file` reads.
 * Returns 0 when every record and every message's bytes agree. */
static int lent_reads_as_handed(wz_dissect_live *lent_h,
                                const unsigned char *file, size_t file_len,
                                size_t expected) {
    wz_dissect_live *handed = NULL;
    wz_dissect_record want[8];
    wz_dissect_record got[8];
    unsigned char want_bytes[64];
    unsigned char got_bytes[64];
    size_t want_n = 999;
    size_t got_n = 999;
    size_t want_len;
    size_t got_len;
    size_t i;
    int rc;

    rc = wz_dissect_pcap_replay(file, file_len, WZ_DISSECT_LIMITS_NONE, &handed);
    CHECK(rc == WZ_DISSECT_OK, "handed replay rc=%d", rc);
    rc = wz_dissect_live_drain(handed, want, 8, &want_n);
    CHECK(rc == WZ_DISSECT_OK, "handed drain rc=%d", rc);
    rc = wz_dissect_live_drain(lent_h, got, 8, &got_n);
    CHECK(rc == WZ_DISSECT_OK, "lent drain rc=%d", rc);
    /* THE POPULATION: a stream of `expected` records, each read back from its
     * bytes, or the comparisons below hold vacuously. */
    CHECK(want_n == expected, "handed: %zu records, expected %zu", want_n,
          expected);
    CHECK(got_n == want_n, "lent: %zu records, handed %zu", got_n, want_n);
    for (i = 0; i < got_n; i++) {
        CHECK(got[i].anchor == want[i].anchor && got[i].kind == want[i].kind &&
                  got[i].origin == want[i].origin,
              "record %zu differs between the lent and the handed handle", i);
        rc = wz_dissect_live_message_bytes(handed, &want[i], want_bytes,
                                           sizeof want_bytes, &want_len);
        CHECK(rc == WZ_DISSECT_OK, "handed bytes of %zu rc=%d", i, rc);
        rc = wz_dissect_live_message_bytes(lent_h, &got[i], got_bytes,
                                           sizeof got_bytes, &got_len);
        CHECK(rc == WZ_DISSECT_OK, "lent bytes of %zu rc=%d", i, rc);
        CHECK(got_len == want_len && memcmp(got_bytes, want_bytes, got_len) == 0,
              "record %zu: the lent handle read other bytes", i);
    }
    wz_dissect_live_close(handed);
    return 0;
}

/* (ABI 50, open-debt item 924) -- A CAPTURE THE CALLER LENDS THE HANDLE.
 *
 * A stream of TCP batches, so there are payloads for the handle to remember the
 * place of rather than copy. Read through wz_dissect_pcap_replay_lent from a
 * heap buffer, and through wz_dissect_live_follow_lent from a container that
 * GROWS BY MOVING: the first half in one buffer, then the whole in another,
 * after which the first is overwritten and freed -- a handle that still read
 * the first would read the overwrite. Both must read what a handle handed the
 * same bytes reads. */
static int check_lent_doors(void) {
    unsigned char frame[64];
    unsigned char one[24 + 16 + 64];
    unsigned char file[24 + 3 * (16 + 64)];
    unsigned char *container;
    unsigned char *half;
    wz_dissect_live *h = NULL;
    size_t frame_len;
    size_t record_len;
    size_t file_len = 24;
    size_t i;
    int rc;

    for (i = 0; i < 3; i++) {
        frame_len = tcp_batch_frame(frame, 1000 + 4 * (unsigned long)i);
        record_len = pcap_of_frames(one, frame, frame_len, 1) - 24;
        if (i == 0) {
            memcpy(file, one, 24);
        }
        memcpy(file + file_len, one + 24, record_len);
        file_len += record_len;
    }

    /* Cast: the C++ syntax check of this file refuses a bare void pointer. */
    container = (unsigned char *)malloc(file_len);
    CHECK(container != NULL, "allocating the lent container");
    memcpy(container, file, file_len);
    rc = wz_dissect_pcap_replay_lent(container, file_len, WZ_DISSECT_LIMITS_NONE,
                                     &h);
    CHECK(rc == WZ_DISSECT_OK, "pcap_replay_lent rc=%d", rc);
    if (lent_reads_as_handed(h, file, file_len, 6) != 0) {
        return 1;
    }
    wz_dissect_live_close(h);
    free(container);

    h = NULL;
    rc = wz_dissect_live_open(WZ_DISSECT_LIMITS_NONE, &h);
    CHECK(rc == WZ_DISSECT_OK, "lent live_open rc=%d", rc);
    half = (unsigned char *)malloc(file_len / 2);
    CHECK(half != NULL, "allocating the first lent container");
    memcpy(half, file, file_len / 2);
    rc = wz_dissect_live_follow_lent(h, half, file_len / 2);
    CHECK(rc == WZ_DISSECT_OK, "follow_lent of the half rc=%d", rc);
    container = (unsigned char *)malloc(file_len);
    CHECK(container != NULL, "allocating the second lent container");
    memcpy(container, file, file_len);
    rc = wz_dissect_live_follow_lent(h, container, file_len);
    CHECK(rc == WZ_DISSECT_OK, "follow_lent of the whole rc=%d", rc);
    memset(half, 0xAA, file_len / 2);
    free(half);
    /* A file's end, as the replay door reaches it, so the two read alike. */
    wz_dissect_live_end(h);
    if (lent_reads_as_handed(h, file, file_len, 6) != 0) {
        return 1;
    }
    /* A shrunk container is refused as the copying door refuses it. */
    rc = wz_dissect_live_follow_lent(h, container, file_len - 1);
    CHECK(rc == WZ_DISSECT_ERR_CONTAINER_SHRANK, "shrunk follow_lent rc=%d", rc);
    wz_dissect_live_close(h);
    free(container);

    /* Nulls are refused before anything is dereferenced or retained. */
    rc = wz_dissect_pcap_replay_lent(NULL, 0, WZ_DISSECT_LIMITS_NONE, &h);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null bytes replay_lent rc=%d", rc);
    rc = wz_dissect_pcap_replay_lent(file, file_len, WZ_DISSECT_LIMITS_NONE, NULL);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null out replay_lent rc=%d", rc);
    rc = wz_dissect_live_follow_lent(NULL, file, file_len);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null handle follow_lent rc=%d", rc);
    return 0;
}

int main(void) {
    /* The symbol/memory-contract revision. A consumer refuses a library whose
     * memory rules moved; this asserts the value the header was written for. */
    /* R311y887 -- 8 since wz_dissect_pcap_census_where_limited joined the
     * symbol set. This header's contract is the symbol SET, not a symbol's
     * signature, so adding one moves the revision; the two statements of that
     * contract had drifted and were reconciled in R311y748. The census DOCUMENT
     * gained a dropped_by_limits key in R311y885 and the WZ_DISSECT_LIMITS_*
     * constants arrived here, and neither moves this number: a document key is
     * read by name and a constant is compiled in, while a symbol is linked. */
    /* R311y913 -- 9 since wz_dissect_readable_surfaces joined it.
     * R311y917 -- 10 since wz_dissect_pcap_fields_limited joined it.
     * R2102 -- 11, and this is the first bump that moves for BOTH halves of
     * the rule: five wz_dissect_live_* symbols, AND the memory contract, which
     * now admits exactly one handle that outlives its call. The second half is
     * why the number is the right place to publish it -- a consumer that
     * refuses a library whose memory rules moved has nothing else to ask.
     * R2108 -- 12, for a THIRD reason: the record's LAYOUT changed. `list_id`
     * widened it 48 -> 56 and moved every field after `flow_id`. A consumer
     * reading by offset cannot notice that, which is why the revision is where
     * it is published -- and why the sizeof/offsetof block above is a pin on
     * THIS side of the boundary rather than a restatement of the Rust one.
     * R2171 -- 13 since wz_dissect_pcap_replay joined the set: the door that
     * reads a capture FILE into the LIVE handle, which is what let a frozen
     * capture drive the binary record family at all. A symbol, so the number
     * moves; the memory rule does not, because the handle it returns is the
     * one wz_dissect_live_close already took back.
     * R2205 -- 14 since wz_dissect_live_message_bytes joined it: the door that
     * hands back the BYTES a record was decoded from. One symbol, and the
     * memory rule deliberately left where it stands -- the bytes go into a
     * buffer the caller owns, so there is nothing new to give back.
     * R2373 -- 15 since wz_dissect_live_follow joined it: the door that feeds a
     * GROWING container into a handle that already exists. One symbol, and
     * neither the memory rule nor the record layout moved. It answers the half
     * of the file question the replay door left open -- that one hands back a
     * NEW handle, and a capture still being written has no moment at which a
     * new handle is the right answer.
     * R2453 -- 16 since wz_dissect_live_census and wz_dissect_live_end joined
     * it: the analysis planes read off an OPEN handle, and the call that
     * declares its feed over. TWO symbols and ONE revision, because they are
     * one capability -- measured, a capture that stops on an unfilled gap
     * reads 32 walked records before the feed is declared over and 94 after,
     * so a census door without the second could not give the answer the
     * container doors give for the same bytes. Neither the memory rule nor the
     * record layout moved: both act on the handle wz_dissect_live_open made,
     * and the one allocation is a string wz_dissect_string_free releases.
     * R2766 -- 17 since wz_dissect_pcap_fields_where_limited joined it: the
     * field document a SELECTOR narrows, which is the row-level answer the
     * census doors could only count. ONE symbol, and neither the memory rule
     * nor the record layout moved.
     * R2773 -- and this line is WHY that revision cost a second hosted round.
     * The commit that moved the library to 17 moved the GATE's pin with it and
     * left this one, the consumer's own assertion, still reading 16. So the
     * exact discipline the header presses on a consumer -- pin the revision,
     * it moves when a symbol does -- was broken by the tree that publishes it,
     * in the same commit that published the move. No local lane sees this
     * file: it is C, compiled by Layer C1bo, which is hosted-only, so the push
     * that moved the number had nothing that could tell it.
     * R2775 (open debt 804) -- and so this line no longer holds a number at
     * all. The header now carries WZ_DISSECT_ABI_REVISION beside the function,
     * and a C consumer's job is the comparison that header recommends: what
     * it COMPILED against, against what it is RUNNING against. The literal
     * this replaced was a fourth place the same fact had to be moved by hand
     * -- the Rust constant, the header macro and the pin gate's
     * EXPECTED_VERSION are the other three -- and the redundancy bought
     * nothing: every way the number could be moved wrongly is already refused
     * by the gate, which reads the define and calls the function. What it DID
     * buy was a stale copy, and a hosted round spent finding it. The
     * deliberate-bump forcing function stays where it belongs, in the gate's
     * pin; this comment keeps its paragraphs as the record of why each
     * revision moved. */
    CHECK(wz_dissect_abi_version() == WZ_DISSECT_ABI_REVISION,
          "abi version is %d but this build was compiled against %d",
          wz_dissect_abi_version(), WZ_DISSECT_ABI_REVISION);

    /* Before anything hands the library a wz_dissect_proto_file. */
    if (check_proto_file_layout() != 0) {
        return 1;
    }

    /* A KeepAlive: one header byte, the smallest complete transport message,
     * so what is under test is the boundary and not a codec. */
    unsigned char keepalive[1] = {0x04};
    char *json = NULL;
    int rc = wz_dissect_transport_message(keepalive, sizeof keepalive, 0, &json);
    CHECK(rc == WZ_DISSECT_OK, "transport_message rc=%d", rc);
    CHECK(json != NULL, "OK came back with no string");
    CHECK(strstr(json, "\"name\"") != NULL, "no field names in %s", json);
    CHECK(strstr(json, "KeepAlive") != NULL, "not a KeepAlive tree: %s", json);
    /* Released through the LIBRARY's free, not the C runtime's: the allocator
     * that made it is the only one that may release it. */
    wz_dissect_string_free(json);

    /* Freeing null is a no-op, so a consumer's cleanup path needs no guard of
     * its own -- the commonest source of a double free at an FFI seam. */
    wz_dissect_string_free(NULL);

    /* A decode failure must be an ERROR CODE. A panic unwinding across
     * extern "C" is undefined behaviour, and this call is what would trip it. */
    char *none = NULL;
    unsigned char empty[1] = {0};
    rc = wz_dissect_transport_message(empty, 0, 0, &none);
    CHECK(rc == WZ_DISSECT_ERR_DECODE, "empty input rc=%d, expected DECODE", rc);
    CHECK(none == NULL, "an error handed back a string");

    /* Nulls are refused before anything is dereferenced. */
    rc = wz_dissect_transport_message(NULL, 0, 0, &none);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null bytes rc=%d", rc);
    rc = wz_dissect_transport_message(keepalive, 1, 0, NULL);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null out rc=%d", rc);

    /* A DAMAGED capture is diagnosed, not crashed on and not silently empty.
     * R311y608 -- the fixture is a TRUNCATED pcapng: the magic and nothing
     * after it. It used to stand for "pcapng", which the reader refused
     * wholesale; it now dispatches on the magic and reads both formats, so what
     * is left here is the claim that actually matters at a C boundary -- a
     * malformed file comes back as a CODE rather than unwinding through it. */
    unsigned char truncated[8] = {0x0A, 0x0D, 0x0D, 0x0A, 0, 0, 0, 0};
    char *summary = NULL;
    rc = wz_dissect_pcap_summary(truncated, sizeof truncated, &summary);
    CHECK(rc == WZ_DISSECT_ERR_BAD_CAPTURE, "truncated pcapng rc=%d", rc);
    CHECK(summary == NULL, "a bad capture handed back a string");

    /* R311y608 -- and a WHOLE capture comes back with its health report. The
     * three counters this reads (`health`, `fragment_stats`,
     * `capture_reported_drops`) had no consumer outside wz-capture's own tests
     * for three rounds; this is the C side of the reader that closed them.
     *
     * The file is a classic pcap laid out by hand -- 24-byte global header
     * (magic, 2.4, zone, sigfigs, snaplen, linktype=1) then one record header
     * (ts_sec, ts_usec, caplen, origlen) and four bytes too short to be a
     * frame. What is under test is the SUMMARY's shape, so the packet only has
     * to reach the walker, not decode. */
    unsigned char pcap[24 + 16 + 4] = {
        0xD4, 0xC3, 0xB2, 0xA1, 0x02, 0x00, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x04, 0x00, 0x01, 0x00, 0x00, 0x00,
        /* record: ts_sec=0, ts_usec=0, caplen=4, origlen=4 */
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00,
        0x04, 0x00, 0x00, 0x00,
        /* the four packet bytes */
        0x00, 0x00, 0x00, 0x00};
    rc = wz_dissect_pcap_summary(pcap, sizeof pcap, &summary);
    CHECK(rc == WZ_DISSECT_OK, "whole pcap rc=%d", rc);
    CHECK(summary != NULL, "OK came back with no string");
    CHECK(strstr(summary, "\"health\"") != NULL, "no health report: %s", summary);
    /* null and 0 are different answers: the classic format has nowhere to
     * record a drop count, so silence must not read as a clean bill. */
    CHECK(strstr(summary, "\"capture_reported_drops\":null") != NULL,
          "silence reported as a figure: %s", summary);
    wz_dissect_string_free(summary);

    /* R311y748 -- and the BOUNDED door is reachable from C at all. A
     * `#[no_mangle] pub extern "C"` function that only Rust tests call is not
     * known to be linkable: the Rust side proves what the caps DO (an eviction
     * that the unbounded door cannot report), and this proves the symbol
     * survives into the cdylib a consumer links against. The two claims are
     * separate and this file owns the second one.
     *
     * The same hand-laid pcap: too small for any cap to bite, which is right
     * here -- what is under test is the symbol and its contract, not the
     * bound. */
    char *bounded = NULL;
    rc = wz_dissect_pcap_summary_bounded(pcap, sizeof pcap, &bounded);
    CHECK(rc == WZ_DISSECT_OK, "bounded summary rc=%d", rc);
    CHECK(bounded != NULL, "OK came back with no string");
    CHECK(strstr(bounded, "\"dropped_by_limits\"") != NULL,
          "the bounded door must still report what its caps cost: %s", bounded);
    wz_dissect_string_free(bounded);

    /* Same memory rule, same refusals: a bad capture is a code here too. */
    bounded = NULL;
    rc = wz_dissect_pcap_summary_bounded(truncated, sizeof truncated, &bounded);
    CHECK(rc == WZ_DISSECT_ERR_BAD_CAPTURE, "bounded truncated rc=%d", rc);
    CHECK(bounded == NULL, "a bad capture handed back a string");
    rc = wz_dissect_pcap_summary_bounded(NULL, 0, &bounded);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "bounded null bytes rc=%d", rc);

    /* (ABI 21) -- THE CAPTURED-FRAME DOOR, reachable from C at all and
     * on the answers a C caller branches on. The Rust side owns the claims that
     * need a real capture (every packet, every prefix, the join against a field
     * row); this file owns the symbol surviving into the cdylib and the contract
     * at the boundary.
     *
     * The same hand-laid pcap: ONE packet, the four bytes after its record
     * header. */
    unsigned char fbuf[8];
    size_t fneeded = 999;

    /* SIZE FIRST: a null `out` with a zero `cap` asks for the length alone. */
    rc = wz_dissect_pcap_frame_bytes(pcap, sizeof pcap, 0, NULL, 0, &fneeded);
    CHECK(rc == WZ_DISSECT_OK, "frame sizing rc=%d", rc);
    CHECK(fneeded == 4, "the packet is four bytes, got %zu", fneeded);

    /* A SHORT BUFFER WRITES NOTHING, and still says how much there is. */
    memset(fbuf, 0xAB, sizeof fbuf);
    fneeded = 999;
    rc = wz_dissect_pcap_frame_bytes(pcap, sizeof pcap, 0, fbuf, 3, &fneeded);
    CHECK(rc == WZ_DISSECT_OK, "short frame buffer rc=%d", rc);
    CHECK(fneeded == 4, "the length is reported whatever the cap, got %zu", fneeded);
    CHECK(fbuf[0] == 0xAB, "a cap below the length must write NOTHING");

    /* AND THEN THE BYTES, into an array this translation unit owns. */
    fneeded = 999;
    rc = wz_dissect_pcap_frame_bytes(pcap, sizeof pcap, 0, fbuf, sizeof fbuf,
                                     &fneeded);
    CHECK(rc == WZ_DISSECT_OK, "frame call rc=%d", rc);
    CHECK(fneeded == 4, "needed=%zu", fneeded);
    CHECK(fbuf[0] == 0 && fbuf[3] == 0 && fbuf[4] == 0xAB,
          "the four packet bytes and nothing past them");

    /* A NUMBER THE CONTAINER DOES NOT HOLD, and a prefix cut inside the record
     * that would hold it. Both are the length you passed and not a bad file,
     * with a `needed` of zero: there is nothing to size for. */
    fneeded = 999;
    rc = wz_dissect_pcap_frame_bytes(pcap, sizeof pcap, 1, fbuf, sizeof fbuf,
                                     &fneeded);
    CHECK(rc == WZ_DISSECT_ERR_NO_SUCH_PACKET,
          "one past the last packet, rc=%d", rc);
    CHECK(fneeded == 0, "a refusal reports no length, got %zu", fneeded);
    fneeded = 999;
    rc = wz_dissect_pcap_frame_bytes(pcap, sizeof pcap - 1, 0, fbuf,
                                     sizeof fbuf, &fneeded);
    CHECK(rc == WZ_DISSECT_ERR_NO_SUCH_PACKET,
          "a prefix cut inside the record, rc=%d", rc);

    /* A CONTAINER THAT DOES NOT READ is BAD_CAPTURE: a pcapng magic and a block
     * whose length word is impossible. */
    unsigned char impossible[12] = {0x0A, 0x0D, 0x0D, 0x0A, 3,    0,
                                    0,    0,    0x4D, 0x3C, 0x2B, 0x1A};
    fneeded = 999;
    rc = wz_dissect_pcap_frame_bytes(impossible, sizeof impossible, 0, fbuf,
                                     sizeof fbuf, &fneeded);
    CHECK(rc == WZ_DISSECT_ERR_BAD_CAPTURE, "an unreadable container, rc=%d", rc);
    CHECK(fneeded == 0, "a failure reports no length, got %zu", fneeded);
    CHECK(WZ_DISSECT_ERR_NO_SUCH_PACKET != WZ_DISSECT_ERR_BAD_CAPTURE &&
              WZ_DISSECT_ERR_NO_SUCH_PACKET != WZ_DISSECT_ERR_BYTES_RETIRED,
          "a missing packet, a bad file and a retired message are three codes");

    /* Nulls are refused before anything is dereferenced. */
    rc = wz_dissect_pcap_frame_bytes(NULL, 0, 0, fbuf, sizeof fbuf, &fneeded);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null container rc=%d", rc);
    rc = wz_dissect_pcap_frame_bytes(pcap, sizeof pcap, 0, fbuf, sizeof fbuf,
                                     NULL);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null needed rc=%d", rc);
    rc = wz_dissect_pcap_frame_bytes(pcap, sizeof pcap, 0, NULL, sizeof fbuf,
                                     &fneeded);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG,
          "a null buffer with a non-zero cap is a caller bug, rc=%d", rc);

    /* R311y851 -- and the CENSUS door is reachable from C at all, with the
     * four plane keys a consumer indexes.
     *
     * What this file owns is the symbol surviving into the cdylib and the
     * document's top-level shape; the Rust side owns the claim that each plane
     * carries what the wire named, which needs a capture with zenoh records in
     * it. Both claims are needed and neither implies the other -- before this
     * round all four planes were compiled into this library and had no symbol,
     * which is precisely the state a Rust-only test cannot detect.
     *
     * The same hand-laid pcap: its single packet decodes to nothing, so every
     * plane is EMPTY here, and that is right for this claim. An empty plane is
     * still a plane -- the assertion is that the keys exist, because a consumer
     * that indexes a key which is absent for an idle capture crashes on the
     * quietest network rather than on the busiest. */
    char *census = NULL;
    rc = wz_dissect_pcap_census(pcap, sizeof pcap, &census);
    CHECK(rc == WZ_DISSECT_OK, "census rc=%d", rc);
    CHECK(census != NULL, "OK came back with no string");
    CHECK(strstr(census, "\"keyexprs\"") != NULL, "no keyexpr plane: %s",
          census);
    CHECK(strstr(census, "\"nodes\"") != NULL, "no node plane: %s", census);
    /* Census revision 20: the node plane's `ends` array is structural, so a
     * linking consumer reads it without testing for the key. */
    CHECK(strstr(census, "\"ends\":[") != NULL, "no ends array: %s", census);
    CHECK(strstr(census, "\"exchanges\"") != NULL, "no query plane: %s", census);
    CHECK(strstr(census, "\"payloads\"") != NULL, "no payload plane: %s",
          census);
    /* The control for the four above: the SUMMARY door must not carry them, or
     * they would not be evidence that this door is what added them. */
    rc = wz_dissect_pcap_summary(pcap, sizeof pcap, &summary);
    CHECK(rc == WZ_DISSECT_OK, "summary rc=%d", rc);
    CHECK(strstr(summary, "\"keyexprs\"") == NULL,
          "the summary carries the keyexpr plane, so the census door is not "
          "what added it: %s",
          summary);
    wz_dissect_string_free(summary);

    /* R311y885 -- the BOUNDED census door is reachable from C, hands back a
     * census, and says what its ceilings cost.
     *
     * The Rust side owns the claim that the live-tap flow cap BITES, which
     * needs a capture of 1 025 distinct 5-tuples. This file owns the two claims
     * that are only true at the boundary: that the symbol survives into the
     * cdylib at all, and that what comes back through it is the CENSUS document
     * rather than the summary -- a door that bounded correctly and returned the
     * wrong document would satisfy every assertion made about the number.
     *
     * dropped_by_limits is asserted on BOTH doors deliberately. It is zero here
     * because this pcap is one packet, and a key that only appeared when a cap
     * bit would leave a consumer unable to tell "no caps" from "caps that did
     * not bite" -- which is the whole reason the group is emitted. */
    char *capped = NULL;
    rc = wz_dissect_pcap_census_bounded(pcap, sizeof pcap, &capped);
    CHECK(rc == WZ_DISSECT_OK, "census_bounded rc=%d", rc);
    CHECK(capped != NULL, "OK came back with no string");
    CHECK(strstr(capped, "\"keyexprs\"") != NULL,
          "the bounded door did not hand back a census: %s", capped);
    CHECK(strstr(capped, "\"dropped_by_limits\"") != NULL,
          "a bounded census that cannot say what it dropped is silent: %s",
          capped);
    CHECK(strstr(census, "\"dropped_by_limits\"") != NULL,
          "the unbounded census must carry the group too, or a reader cannot "
          "tell no-caps from caps-that-did-not-bite: %s",
          census);
    wz_dissect_string_free(capped);
    wz_dissect_string_free(census);

    /* R311y887 -- the PARAMETERISED census door, and the claim that matters at
     * this boundary: the preset really is an argument.
     *
     * The Rust side owns the byte-for-byte equalities against the three named
     * doors. This file owns what only C can say: that the symbol is in the
     * cdylib with the signature the header declares, that the two
     * WZ_DISSECT_LIMITS_* macros a consumer compiles in are the values the
     * library reads, and that an UNKNOWN preset is refused rather than falling
     * back to unbounded -- the failure that would hand a caller an uncapped
     * read while it believed otherwise. */
    char *limited = NULL;
    rc = wz_dissect_pcap_census_where_limited(pcap, sizeof pcap, "",
                                              WZ_DISSECT_LIMITS_LIVE_TAP,
                                              &limited);
    CHECK(rc == WZ_DISSECT_OK, "census_where_limited rc=%d", rc);
    CHECK(limited != NULL, "OK came back with no string");
    CHECK(strstr(limited, "\"keyexprs\"") != NULL,
          "the limited door did not hand back a census: %s", limited);
    CHECK(strstr(limited, "\"dropped_by_limits\"") != NULL,
          "a bounded census that cannot say what it dropped is silent: %s",
          limited);
    wz_dissect_string_free(limited);

    limited = NULL;
    rc = wz_dissect_pcap_census_where_limited(pcap, sizeof pcap, "",
                                              WZ_DISSECT_LIMITS_NONE, &limited);
    CHECK(rc == WZ_DISSECT_OK, "census_where_limited NONE rc=%d", rc);
    CHECK(limited != NULL, "OK came back with no string");
    wz_dissect_string_free(limited);

    limited = NULL;
    rc = wz_dissect_pcap_census_where_limited(pcap, sizeof pcap, "", 12345,
                                              &limited);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG,
          "an unknown preset must be refused, not read as unbounded: rc=%d",
          rc);
    CHECK(limited == NULL, "a refused preset handed back a string");

    /* R311y917 -- the FIELD layer under a ceiling, on the same claim: the
     * symbol is in the cdylib with the signature the header declares, the
     * preset really is an argument, and an unknown one is refused rather than
     * read as unbounded. The Rust side owns the byte-for-byte equalities
     * against the two field doors this one subsumes. */
    char *bounded_fields = NULL;
    rc = wz_dissect_pcap_fields_limited(pcap, sizeof pcap, 0, "",
                                        WZ_DISSECT_LIMITS_LIVE_TAP,
                                        &bounded_fields);
    CHECK(rc == WZ_DISSECT_OK, "fields_limited rc=%d", rc);
    CHECK(bounded_fields != NULL, "OK came back with no string");
    CHECK(strstr(bounded_fields, "\"stream_flows\"") != NULL,
          "the limited door did not hand back a field document: %s",
          bounded_fields);
    CHECK(strstr(bounded_fields, "\"dropped_by_limits\"") != NULL,
          "a bounded field listing that cannot say what it dropped is silent: %s",
          bounded_fields);
    wz_dissect_string_free(bounded_fields);

    bounded_fields = NULL;
    rc = wz_dissect_pcap_fields_limited(pcap, sizeof pcap, 0, "",
                                        WZ_DISSECT_LIMITS_NONE,
                                        &bounded_fields);
    CHECK(rc == WZ_DISSECT_OK, "fields_limited NONE rc=%d", rc);
    CHECK(bounded_fields != NULL, "OK came back with no string");
    wz_dissect_string_free(bounded_fields);

    bounded_fields = NULL;
    rc = wz_dissect_pcap_fields_limited(pcap, sizeof pcap, 0, "", 12345,
                                        &bounded_fields);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG,
          "an unknown preset must be refused on the field door too: rc=%d", rc);
    CHECK(bounded_fields == NULL, "a refused preset handed back a string");

    /* Same memory rule, same refusals -- through BOTH census doors. */
    capped = NULL;
    rc = wz_dissect_pcap_census_bounded(truncated, sizeof truncated, &capped);
    CHECK(rc == WZ_DISSECT_ERR_BAD_CAPTURE, "census_bounded truncated rc=%d",
          rc);
    CHECK(capped == NULL, "a bad capture handed back a string");
    rc = wz_dissect_pcap_census_bounded(NULL, 0, &capped);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "census_bounded null bytes rc=%d",
          rc);

    census = NULL;
    rc = wz_dissect_pcap_census(truncated, sizeof truncated, &census);
    CHECK(rc == WZ_DISSECT_ERR_BAD_CAPTURE, "census truncated rc=%d", rc);
    CHECK(census == NULL, "a bad capture handed back a string");
    rc = wz_dissect_pcap_census(NULL, 0, &census);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "census null bytes rc=%d", rc);

    /* R311y854 -- the SELECTOR doors are reachable from C, and the two halves
     * of their contract hold across the boundary.
     *
     * The Rust side owns the claim that a selector narrows what the census
     * reports, which needs a capture with two keyexprs in it. This file owns
     * the two claims that are only true at the boundary: that both symbols
     * survive into the cdylib, and that a malformed selector comes back as
     * WZ_DISSECT_ERR_SELECTOR -- its OWN code -- with no string to free, while
     * the diagnostic call SUCCEEDS on the same text and hands one back. A
     * consumer that could not tell those two apart would either leak or free a
     * pointer it never received. */
    char *narrowed = NULL;
    rc = wz_dissect_pcap_census_where(pcap, sizeof pcap, "", &narrowed);
    CHECK(rc == WZ_DISSECT_OK, "empty selector rc=%d", rc);
    CHECK(narrowed != NULL, "OK came back with no string");
    CHECK(strstr(narrowed, "\"narrowed_by_selector\":false") != NULL,
          "the node plane must say it takes no selector: %s", narrowed);
    wz_dissect_string_free(narrowed);

    narrowed = NULL;
    rc = wz_dissect_pcap_census_where(pcap, sizeof pcap, "key === x", &narrowed);
    CHECK(rc == WZ_DISSECT_ERR_SELECTOR, "bad selector rc=%d, expected %d", rc,
          WZ_DISSECT_ERR_SELECTOR);
    CHECK(narrowed == NULL, "a refused selector handed back a string");

    char *verdict = NULL;
    rc = wz_dissect_selector_diagnose("key === x", &verdict);
    CHECK(rc == WZ_DISSECT_OK, "diagnose rc=%d -- a refused selector is a "
                               "successful diagnosis, not an error", rc);
    CHECK(verdict != NULL, "OK came back with no string");
    CHECK(strstr(verdict, "\"ok\":false") != NULL, "not a refusal: %s", verdict);
    CHECK(strstr(verdict, "\"at\":") != NULL, "no position: %s", verdict);
    wz_dissect_string_free(verdict);

    verdict = NULL;
    rc = wz_dissect_selector_diagnose("key == demo/**", &verdict);
    CHECK(rc == WZ_DISSECT_OK, "diagnose rc=%d", rc);
    /* Revision 2 closes with the lexer's tokens, byte spans into
     * the selector above, so a consumer colours the selector off this walk.
     * Revision 3 moves the position of an unfinished selector to its byte
     * length and lists `zid` among an unknown field's candidates. Revision 4
     * adds `value` and `node` to those candidates and reads the escapes of a
     * quoted value; none of it is on this success branch. Revision 5 reads a
     * word that is no field as a PATH into the record's dissection, adds the
     * list operators and two token classes for a list's braces; again none of
     * it is on this branch. Nor is revision 6's, the row's facts as fields.
     * Revision 7 adds each token's `role`, what the parser read it as.
     * Revision 8 is `zenoh` joining the fields, and nothing on this branch.
     * Revision 9 is its words becoming the sequential test's three, and
     * nothing on this branch either; nor is revision 10, the four e2e fields
     * joining, nor revision 11, `row` joining, nor revision 12, the dates,
     * clock times and units of `time` and the intervals, and `zids` and
     * `session`, joining, nor revision 13, a zone rule after a time, nor
     * revision 14, `iface` and `iface.all` joining, nor revision 15, `time`
     * read to the nanosecond and `iface` read of the row's packet.
     * (Not quoted here: its double star followed by a slash would open a
     * nested comment, which -Werror=comment refuses.) */
    CHECK(strcmp(verdict,
                 "{\"document\":{\"name\":\"selector_diagnose\",\"revision\":15},"
                 "\"ok\":true,\"tokens\":["
                 "{\"start\":0,\"end\":3,\"kind\":\"word\",\"role\":\"field\"},"
                 "{\"start\":4,\"end\":6,\"kind\":\"operator\",\"role\":\"operator\"},"
                 "{\"start\":7,\"end\":14,\"kind\":\"word\",\"role\":\"value\"}]}") == 0,
          "not a pass: %s", verdict);
    wz_dissect_string_free(verdict);

    /* R311y855 -- the FIELD door is reachable from C, and its document has the
     * shape a consumer indexes: both flow halves and the honesty valve on the
     * second read. The Rust side owns the claim that a tree and its coordinate
     * are correct, which needs a capture with zenoh messages in it; this file
     * owns that the symbol survives into the cdylib and that the top-level keys
     * are there for an idle capture too -- a consumer that indexes a key which
     * is absent on quiet traffic crashes on the quietest network. */
    char *fields = NULL;
    rc = wz_dissect_pcap_fields(pcap, sizeof pcap, 0, &fields);
    CHECK(rc == WZ_DISSECT_OK, "fields rc=%d", rc);
    CHECK(fields != NULL, "OK came back with no string");
    CHECK(strstr(fields, "\"stream_flows\"") != NULL, "no stream half: %s",
          fields);
    CHECK(strstr(fields, "\"datagram_flows\"") != NULL, "no datagram half: %s",
          fields);
    CHECK(strstr(fields, "\"capture_reread\":true") != NULL,
          "the datagram half must say whether it could read the file again: %s",
          fields);
    wz_dissect_string_free(fields);

    /* Same memory rule, same refusals. */
    fields = NULL;
    rc = wz_dissect_pcap_fields(truncated, sizeof truncated, 0, &fields);
    CHECK(rc == WZ_DISSECT_ERR_BAD_CAPTURE, "fields truncated rc=%d", rc);
    CHECK(fields == NULL, "a bad capture handed back a string");
    rc = wz_dissect_pcap_fields(NULL, 0, 0, &fields);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "fields null bytes rc=%d", rc);

    /* R311y856 -- the payload seam a program LINKS. The Rust side owns the
     * claim that a declared rule decodes real bytes, which needs a capture
     * with a payload in it; this file owns that both symbols survive into the
     * cdylib, that the declaration dialect is accepted here, and that an
     * uninstallable declaration is REFUSED rather than silently dropped --
     * the silence that would leave a reader blaming the traffic for their own
     * rule. */
    char *decoded = NULL;
    rc = wz_dissect_pcap_fields_with_payloads(pcap, sizeof pcap, 0,
                                              "demo/temp=protobuf", &decoded);
    CHECK(rc == WZ_DISSECT_OK, "fields_with_payloads rc=%d", rc);
    CHECK(decoded != NULL, "OK came back with no string");
    CHECK(strstr(decoded, "\"stream_flows\"") != NULL,
          "the declared door must still be the field layer: %s", decoded);
    wz_dissect_string_free(decoded);

    decoded = NULL;
    rc = wz_dissect_pcap_fields_with_payloads(pcap, sizeof pcap, 0,
                                              "demo/temp=nosuchformat",
                                              &decoded);
    CHECK(rc == WZ_DISSECT_ERR_DECLARATION,
          "an unknown format must be its own refusal, got rc=%d", rc);
    CHECK(decoded == NULL, "a refused declaration handed back a string");

    /* An end-to-end PROFILE is a declaration too (field-document revision 34):
     * a line that opens with a brace registers one, a rule names it, and the
     * entries of the keys that rule covers gain an `e2e` block. This capture
     * holds no traffic, so no block can appear in it; the Rust side owns what
     * the block says, over captures that do. This owns that the dialect crosses
     * the boundary: a profile and a rule that names it install, the diagnostic
     * reads the profile as a format definition, and a profile which does not
     * read is refused like any other line. */
    char profile_decl[1024];
    snprintf(profile_decl, sizeof profile_decl,
             "#c-demo=%s\ndemo/temp=c-demo@pkg.Msg\n", e2e_profile);
    decoded = NULL;
    rc = wz_dissect_pcap_fields_with_payloads(pcap, sizeof pcap, 0,
                                              profile_decl, &decoded);
    CHECK(rc == WZ_DISSECT_OK, "a profile declaration rc=%d", rc);
    CHECK(decoded != NULL, "OK came back with no string");
    CHECK(strstr(decoded, "\"stream_flows\"") != NULL,
          "a profile declaration must still be the field layer: %s", decoded);
    wz_dissect_string_free(decoded);

    char *profile_verdict = NULL;
    rc = wz_dissect_declarations_diagnose(profile_decl, &profile_verdict);
    CHECK(rc == WZ_DISSECT_OK, "profile diagnose rc=%d", rc);
    CHECK(strstr(profile_verdict, "\"ok\":true,\"installed\":2") != NULL,
          "a profile and its rule must verify: %s", profile_verdict);
    CHECK(strstr(profile_verdict,
                 "{\"line\":0,\"kind\":\"format_definition\"}") != NULL,
          "a profile reads as a format definition: %s", profile_verdict);
    wz_dissect_string_free(profile_verdict);

    decoded = NULL;
    rc = wz_dissect_pcap_fields_with_payloads(
        pcap, sizeof pcap, 0, "#c-demo={\"name\":\"other\"}\n", &decoded);
    CHECK(rc == WZ_DISSECT_ERR_DECLARATION,
          "a profile that does not read must be refused, got rc=%d", rc);
    CHECK(decoded == NULL, "a refused profile handed back a string");

    /* And the diagnostic answers with no capture at all, which is the whole
     * point of it: a UI asks while the text is being typed. */
    char *declared = NULL;
    rc = wz_dissect_declarations_diagnose("demo/temp=protobuf", &declared);
    CHECK(rc == WZ_DISSECT_OK, "diagnose rc=%d", rc);
    /* Revision 2 names the KIND each line was read as, and a rule its position
     * among the rules: the number a field row's matched_rule.index reports.
     * Revision 3 adds the kind `schema_file`, which this text has none of.
     * Revision 4 adds the kind `segment_rule`, which it has none of either,
     * and revision 5 the kind `key_binding`, nor that. Revision 6 names the
     * types of a ROS definition file's line, and revision 7 adds the kinds of
     * a described transfer; this text declares none. */
    CHECK(strcmp(declared,
                 "{\"document\":{\"name\":\"declarations_diagnose\",\"revision\":7},"
                 "\"ok\":true,\"installed\":1,\"lines\":[{\"line\":0,"
                 "\"kind\":\"format_rule\",\"pattern\":\"demo/temp\","
                 "\"rule_index\":0}]}") == 0,
          "a good declaration text must verify: %s", declared);
    wz_dissect_string_free(declared);

    declared = NULL;
    rc = wz_dissect_declarations_diagnose("nonsense", &declared);
    CHECK(rc == WZ_DISSECT_OK, "a refusal is a successful diagnosis, rc=%d", rc);
    CHECK(strstr(declared, "\"ok\":false") != NULL, "verdict: %s", declared);
    CHECK(strstr(declared, "\"line\":0") != NULL,
          "the verdict must name the line: %s", declared);
    wz_dissect_string_free(declared);

    /* The same escaped key, quoted and bare: one is a rule about the key a:b,
     * the other names a field, and the verdict now says which. */
    declared = NULL;
    rc = wz_dissect_declarations_diagnose("a\\:b=protobuf\na:b=protobuf", &declared);
    CHECK(rc == WZ_DISSECT_OK, "diagnose rc=%d", rc);
    CHECK(strstr(declared, "\"kind\":\"format_rule\",\"pattern\":\"a:b\"") != NULL &&
              strstr(declared, "\"kind\":\"field_name\",\"pattern\":\"a\"") != NULL,
          "each line must say the kind it was read as: %s", declared);
    wz_dissect_string_free(declared);

    /* (ABI 28) One key expression, judged. A pattern the drop-in's constructor
     * refuses is refused here, and the verdict names the chunk, the byte and the
     * reason; the declaration door agrees. */
    {
        char *key = NULL;
        rc = wz_dissect_keyexpr_diagnose("demo/**", &key);
        CHECK(rc == WZ_DISSECT_OK, "keyexpr diagnose rc=%d", rc);
        CHECK(strcmp(key,
                     "{\"document\":{\"name\":\"keyexpr_diagnose\",\"revision\":1},"
                     "\"ok\":true}") == 0,
              "a key expression must verify: %s", key);
        wz_dissect_string_free(key);

        key = NULL;
        rc = wz_dissect_keyexpr_diagnose("demo//pose", &key);
        CHECK(rc == WZ_DISSECT_OK, "a refusal is a successful diagnosis, rc=%d", rc);
        CHECK(strstr(key, "\"ok\":false,\"chunk\":1,\"offset\":5,"
                          "\"reason\":\"empty_chunk\"") != NULL,
              "the verdict must name the place: %s", key);
        wz_dissect_string_free(key);

        key = NULL;
        rc = wz_dissect_declarations_diagnose("demo//pose=protobuf", &key);
        CHECK(rc == WZ_DISSECT_OK, "diagnose rc=%d", rc);
        CHECK(strstr(key, "\"chunk\":1,\"offset\":5,\"reason\":\"empty_chunk\"") != NULL,
              "the declaration door must refuse what the key door refuses, at the "
              "same place: %s", key);
        wz_dissect_string_free(key);

        rc = wz_dissect_keyexpr_diagnose(NULL, &key);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "a NULL key is an argument error");
    }

    /* R311y913 (unregistered item 435) -- the library says what it can READ,
     * with no capture. The two lists are the same strings `wz-analyze --help`
     * prints, derived from the link-type match and the two body dispatches, so
     * a consumer and a person at a terminal are told one fact.
     *
     * Checked from C rather than only from Rust because that is what this lane
     * is for: the door takes ONE out-parameter and no bytes, which is a calling
     * convention nothing else here exercises. */
    char *surfaces = NULL;
    rc = wz_dissect_readable_surfaces(&surfaces);
    CHECK(rc == WZ_DISSECT_OK, "readable_surfaces rc=%d", rc);
    CHECK(surfaces != NULL, "OK came back with no string");
    CHECK(strstr(surfaces, "\"link_types\"") != NULL, "no link types in %s",
          surfaces);
    /* A NAME rather than only the key: an empty list would satisfy the key. */
    CHECK(strstr(surfaces, "ETHERNET") != NULL,
          "the link-type line must name a type it reads: %s", surfaces);
    CHECK(strstr(surfaces, "\"z64\"") != NULL, "no z64 bodies in %s", surfaces);
    CHECK(strstr(surfaces, "/qos") != NULL,
          "the z64 line must name a body it opens: %s", surfaces);
    /* The payload formats this build can decode, by name, so a settings screen
     * can list its sub-decoders instead of keeping a copy. An array and a NAME
     * in it: an empty array would satisfy the key alone. */
    CHECK(strstr(surfaces, "\"payload_formats\":[") != NULL,
          "no payload formats in %s", surfaces);
    CHECK(strstr(surfaces, "\"json\"") != NULL,
          "the payload formats must name a decoder this build has: %s",
          surfaces);
    wz_dissect_string_free(surfaces);

    /* Null out is the argument error, not a crash -- the rule every door here
     * follows, and this one has no other argument to get wrong. */
    rc = wz_dissect_readable_surfaces(NULL);
    CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG,
          "a null out-pointer must be refused, got rc=%d", rc);

    /* R2100 (open-debt item 509) -- THE REVISION EVERY DOCUMENT CARRIES, read
     * from the side that needs it.
     *
     * wz_dissect_abi_version() above is the SYMBOL contract and is defined not
     * to move for a JSON change. That left a key RENAME or REMOVAL -- a real
     * break for a consumer reading by name, which is what this header tells it
     * to do -- with no number anywhere that could express it. Each document now
     * opens with its own, so a consumer pins the shape it was written against
     * and refuses one it has not seen, exactly as it already does with the ABI
     * revision.
     *
     * Asserted HERE and not only in Rust because that is the whole claim: a
     * revision a linking program cannot read is not a signal to a consumer. */
    /* R2114 (open-debt item 237) -- the expected revision is PER DOCUMENT now,
     * because `readable_surfaces` moved to 2 when it grew
     * `payload_field_types`. A single literal 1 across the table would have
     * had to become "any number" the first time one moved, and "any number" is
     * the assertion that stops noticing -- which is the whole point of a
     * consumer pinning the shape it was written against. */
    struct {
        const char *name;
        unsigned revision;
        char *doc;
    } revisioned[24];
    revisioned[0].name = "census";
    /* R2119 (open-debt item 455) -- 2: the census announced `first_packet`'s
     * retirement beside its successor `first_anchor`.
     * R2123 (open-debt item 453) -- 3: that key is now GONE, and the row gained
     * `anchor_intervals`. A consumer written against revision 1 or 2 that reads
     * `first_packet` gets nothing here, which is exactly what the revision
     * number exists to let it notice before parsing.
     * R2175 (item 552) -- 4, and NO KEY MOVED. This revision declares the five
     * keys on these rows whose VALUE comes from a closed set -- `kind`, `mode`,
     * `offset_space`, `asker`, `declarer` -- so a word joining one of them
     * costs a revision from now on. Ask wz_dissect_readable_surfaces for the
     * words.
     * R2180 (item 554) -- 5, and again NO KEY MOVED for a consumer's purposes:
     * the envelope now carries `planes`, the list of this document's top-level
     * keys that are planes, so `exchanges: null` is readable as "a plane this
     * build cannot feed" instead of by knowing which keys are planes.
     * R2184 (item 556) -- 6, and again no key: this revision says of each of
     * those five families whether the WORD decides which keys arrive beside it.
     * All five are passengers here -- these rows write every key and put `null`
     * where a value does not apply -- which is a promise a consumer can now
     * read rather than infer.
     * R2211 (item 565) -- 7. ⚠ THIS LINE WAS LEFT AT 6 BY THAT ROUND AND LAYER
     * C1bo HAS BEEN RED EVER SINCE, which is the failure the `summary` comment
     * below already describes happening a second time: the literal is the
     * consumer's own on purpose, so nothing in the Rust crate can move it and
     * only this lane sees it. It is repaired here by R2223 rather than in a
     * round of its own because that round is adding a revision to the FIELD
     * document three lines down and would otherwise leave the same red
     * standing on a second row.
     * Round 2447 (item 696) -- 8: every flow object says WHICH LINK it was read
     * off, and a raweth endpoint's `addr` stops being spelled as an IPv6
     * address. An addition, so revision 7 retires nothing.
     * ⚠ AND THE SAME MISS HAPPENED A THIRD TIME. That round moved the document
     * and left this literal at 7, so Layer C1bo went red on the commit that did
     * it and stayed red -- found by R2453 (item 700), which was adding a
     * different door entirely and could not push past this lane. Repaired here
     * rather than deferred, for the reason the R2211 paragraph above gives.
     * The number is taken from `wz_capture::doc_revision`, which is where the
     * revision is DECLARED; reading it off the document this line checks would
     * agree with any value, which is the whole reason this literal is the
     * consumer's own.
     * R2454 (item 698) -- 9: a VSOCK endpoint's `addr` stops being spelled as
     * an IPv6 address. Context id 2 read `200:0:0:0`, the little-endian cid
     * through the branch that made a MAC read `3003:c837:25a1`, and now reads
     * `2`. NO KEY MOVED and no declared axis moved, so this number is the
     * entire notice -- which makes THIS line the one a consumer of this ABI
     * would notice it by, and moving it here in the same edit as the emitter is
     * the only reason the fourth miss did not happen.
     * R2456 (item 701) -- 10: each `nodes[]` entry gained `last_anchor` and
     * `anchors_exact`, so a consumer can say a node STOPPED appearing. NO KEY
     * MOVED here either, and for a reason worth stating on this line: both
     * words were already in the census key set, spelled by `keyexprs.rows[]`,
     * because that set is over the whole document rather than per plane. So a
     * consumer diffing key sets between 9 and 10 finds nothing and THIS number
     * is again the entire notice. Moved in the same edit as the emitter, which
     * is the discipline the paragraph above was written after three misses.
     * R2457 (item 702) -- 11: the keyexpr id space's unit became the SESSION,
     * so a reference published on a session's second link resolves instead of
     * rendering unresolved. A value moved under stationary keys, so once more
     * this number is the entire notice.
     * ⚠ AND THE DISCIPLINE FAILED ON THAT ROUND. R2457 did not move this line,
     * and R2458 did not move the `fields` one below, so Layer C1bo went red on
     * the census row with the fields row stale BEHIND it -- the same fail-fast
     * shape the `fields` comment records for R2447 and R2453, arriving a second
     * time. Four leaks of one class is why R2463 stopped writing paragraphs
     * here and built `scripts/lib/doc_revision_consumer_pin.py`: it reads
     * `doc_revision::DOCUMENT_HISTORY` and this file, reports EVERY stale pin
     * rather than only the first, and runs in pre-push in about a second.
     * R2630 (item 745) -- 12: `dropped_by_limits` gains `scouting`, the SCOUT
     * and HELLO datagrams a `frames_per_flow` ceiling evicted.
     * 13: the ZID values change SPELLING under stationary keys.
     * `nodes[].zid` and `interests[].declarer_zid` were each wire byte in turn
     * and are zenoh's spelling now, the little-endian id read as a u128 (the
     * bytes reversed, a leading zero nibble dropped), which is what zenohd
     * logs. No key moves; the number is the whole notice.
     * 14: an IPv6 `addr` changes SPELLING under its stationary key.
     * Sixteen bytes were eight hex groups with no `::` (the loopback read
     * `0:0:0:0:0:0:0:1`) and are RFC 5952's text now (`::1`), which is what
     * zenohd logs. IPv4, MAC and vsock endpoints are as they were. No key
     * moves; the number is the whole notice.
     * 15: every endpoint of every flow object gains `family`, `ipv4` or
     * `ipv6` on a TCP or UDP link and `null` on a link that does not address
     * by IP. One key and one word set, a passenger; nothing retires.
     * 16: a counter that can pass 2^53 - 1 is a decimal string beyond that
     * line and a bare number up to it (`json::u64_into`), so a consumer
     * whose JSON reader holds a double reads no wrong digit.
     * 17: every latency object gains `min_ns`, `max_ns`, `mean_ns` and
     * `total_ns`, the same samples as the `*_ms` figures measured without
     * truncating each end to its millisecond; four keys arrive, nothing
     * retires, and the `*_ns` cells take the integer line. A record behind a
     * hole in a TCP stream is timed by its own packet and no longer by the
     * capture's end, which moves values under stationary keys.
     * 18: a flow whose capture holds no InitAck has its fragment chains
     * followed, so its `unresolvable_fragments` counts the fragments that ended
     * a chain and no longer every fragment, its `fragment_chains` counts the
     * chains and the messages they reassembled reach the keyexpr, exchange and
     * payload planes. `fragment_chains` gains `aborted_unresolvable`; counts
     * move under stationary keys; nothing retires.
     * 19: a narrowed census gains `ambiguous_zid_prefixes`, present only when
     * a selector's `zid` prefix began two or more of the capture's zids; and
     * a prefix that names one node now selects that node's records.
     * 20: the node plane gains `ends[]`, the end of a discovery flow a node
     * sent from. Three keys (`ends`, `node`, `sender_end`) and one passenger family;
     * no value moves under an old key.
     * 21: `dropped_by_limits.caps` gains `frames_total`, the ceiling over every
     * flow. A key arrives; nothing retires.
     * 22: a `Join` on a link with a handshake is inadmissible there, and the
     * node it names is counted under `evidence.inadmissible`. Values move under
     * stationary keys.
     * 23: a reply carrying a put leaves its `e2e` terms undecided under a
     * selector, as a published sample's are, where they were `none`. Values
     * move under stationary keys.
     * 24: `fragment_chains.aborted_superseded` counts the chains a restart
     * stranded, off the router's word for the other chain a fragment ended;
     * it read 0 on every capture before. Values move under stationary keys.
     * 25: the document gains `observed` (`messages`, `trimmed`, `unobserved`
     * and the packet `interval` they span), and a live handle's census goes
     * on across a front trim, counting what its planes folded since they
     * began.
     * 26: an Interest's restricted key is read in the table its options
     * byte's M bit names. Values move under stationary keys.
     * 27: an unresolved alias says where it first missed and whether it was
     * declared after; the exchange plane gains `maybe_other_link`; a reply
     * pairs with its request across a named session's links.
     * 28: `dropped_by_limits.caps` gains `chain_bytes`, the bytes one fragment
     * chain may join. A key arrives; nothing retires.
     * 29: a `row` term is read against the places the documents give the
     * rows, so the narrowed planes count such a record matched or rejected
     * where they counted it undecided. Values move under stationary keys.
     * 30: `dropped_by_limits.caps` gains `stream_bytes_total`, the bytes every
     * TCP flow keeps together. A key arrives; nothing retires.
     * 31: `dropped_by_limits` gains `bodies` and `body_bytes`, what the byte
     * ceiling took from rows that stay, and the payload plane `retired`. Keys
     * arrive; nothing retires.
     * 32: `cause` gains `declaration_let_go`. A word arrives; nothing
     * retires. */
    revisioned[0].revision = 32;
    revisioned[0].doc = NULL;
    rc = wz_dissect_pcap_census(pcap, sizeof pcap, &revisioned[0].doc);
    CHECK(rc == WZ_DISSECT_OK, "census rc=%d", rc);
    revisioned[1].name = "summary";
    /* R2121 (item 460) -- 2 when the skip census gained `inert_counters`.
     * R2122 (item 238) -- 3 when the health document's `framing` group stopped
     * disagreeing with the capture report's and gained the two counters the
     * report had carried since R311y624.
     *
     * THIS LITERAL IS THE CONSUMER'S OWN, and that is why it is not derived
     * from the Rust table: a check that read the number out of the thing it is
     * checking would agree with any value. The cost is that a revision bump
     * must be written here too, and R2121 did not -- it moved the summary to 2,
     * ran the crate tests, and left this at 1, which only this lane can see.
     * R2630 (item 745) -- 4: the health object's `dropped_by_limits` gains
     * `scouting`, a key `datagram_flows[]` rows already carried undeclared.
     * 5: the summary's counters follow the integer line (see the census).
     * 6: the transport checksum gained a fourth state, `partial`: the key
     * `transport_checksum_partial` arrives under `health.streams`, and
     * `transport_checksum_invalid` stops counting a segment the sender's
     * transmit offload left unfinished.
     * 7: `dropped_by_limits.caps` gains `frames_total`, the ceiling over every
     * flow. A key arrives; nothing retires.
     * 8: `skips` gains `link_type_interfaces`, the unread interfaces each with
     * its link type and count. A key arrives; nothing retires.
     * 9: the document gains `comments`, the pcapng capture's commented packets
     * counted and its section comments carried. Eight keys arrive; nothing
     * retires.
     * 10: `dropped_by_limits.caps` gains `chain_bytes`. A key arrives; nothing
     * retires.
     * 11: `dropped_by_limits.caps` gains `stream_bytes_total`. A key arrives;
     * nothing retires.
     * 12: both `sequence` groups gain `reordered`, `unfilled`, `pending` and
     * `untracked`, what became of the SNs the gaps skipped. Keys arrive;
     * nothing retires.
     * 13: `dropped_by_limits` gains `bodies` and `body_bytes`. Keys arrive;
     * nothing retires. */
    revisioned[1].revision = 13;
    revisioned[1].doc = NULL;
    rc = wz_dissect_pcap_summary(pcap, sizeof pcap, &revisioned[1].doc);
    CHECK(rc == WZ_DISSECT_OK, "summary rc=%d", rc);
    revisioned[2].name = "fields";
    /* R2175 (item 552) -- 2 when the PAYLOAD PLANE joined the pin. Revision 1
     * covered the document as emitted with no mapping declared, so
     * `payload_decode` and its fifteen keys were emitted under no
     * revision at all, and its `state` vocabulary widened at R2170 with nothing
     * to say so.
     * R2182 (item 555) -- 3 when `fields[].kind` gained a declared vocabulary.
     * The tree's own discriminant: eight words, and the surface that reported
     * this had seven, because `opaque` is the arm no capture produces.
     * R2184 (item 556) -- 4 when every family here said whether its word
     * decides the keys beside it. THREE of the six do: `kind`, `state` and
     * `offset_space`, the last through two row emitters rather than two arms
     * of one match. Reading `value` off an `opaque` field is the parse this
     * revision exists to stop.
     * R2223 (item 573) -- 5 when a walked message row gained `carried`, the
     * listing of which MESSAGES it holds and where their bytes are. The word is
     * a closed family, which `name` could never be: `name` is every field name
     * at every depth of the tree, so a consumer splitting traffic by message
     * was testing an open set against a hand-written list.
     * R2440 (item 691) -- 6 when `keyexpr` joined every `carried` entry,
     * RESOLVED, whatever the caller declared. It moves no declared axis, which
     * doc_revision states rather than hides.
     * Round 2447 (item 696) -- 7: the census row's twin. Both of this
     * document's flow objects gain `link`, because both render one shared flow
     * key, and a raweth endpoint's `addr` stops being spelled as an IPv6
     * address.
     * ⚠ BOTH OF THOSE LEFT THIS LITERAL AT 5, so this row was red BEHIND the
     * census row above -- a second stale pin the loop could not report, because
     * it stops at the first. Worth the sentence: repairing only the row that
     * FIRED would have moved the failure rather than reduced it. Both are
     * repaired by R2453 (item 700), from wz_capture::doc_revision and not from
     * the emitted document.
     * R2454 (item 698) -- 8: the census row's twin once more. Both flow objects
     * here render the shared key whose vsock endpoints stopped being spelled as
     * IPv6 addresses. No key moved; see the census row above.
     * R2458 (item 703) -- 9: `keyexpr_cause` arrives on every `carried[]` entry,
     * and under stationary keys this document's two flow folders stopped each
     * building their own keyexpr id space. An ADDITION plus a value that moved,
     * so the number is again the notice.
     * ⚠ THIS IS THE ROW THAT STOOD STALE BEHIND THE CENSUS ONE, for the third
     * time in this file's history. It was invisible because the C loop's
     * `CHECK` aborts, so Layer C1bo can only ever report the FIRST mismatch --
     * which is why the gate R2463 added reports all of them at once.
     * R2629 (item 744) -- 10: a datagram flow's `messages` gains its SCOUT and
     * HELLO rows, which no revision rendered, and `carried[].message` gains
     * `Scout` and `Hello`, read in the scouting MID space.
     * R2630 (item 745) -- 11: `dropped_by_limits` gains `scouting`, the same
     * addition the census row above records.
     * R2706 -- 12: every row gains `above_transport`, carrying the session's
     * own verdict on what that frame held above the transport layer. It is the
     * only route to a record whose bytes were never contiguous on the wire --
     * a completed fragment chain's -- which this document could not reach by
     * walking the row a second time, and the only word that separates a body
     * the session could not decompress from a MID this build does not know.
     * ⚠ The spans under `above_transport.carried` when the word is
     * `reassembled` index the reader's own joined buffer and are NOT capture
     * offsets.
     * 13: `selected` and its four words are DECLARED. The selector
     * door wrote them from R2766 on; no revision named the key and no family
     * held the words, so a switch over them had nothing to pin.
     * 14: rows gain `sn`, `chain`, `first_byte` and `l2`, flows
     * gain `context`, and the document gains `reassembly` -- verdicts the
     * session reached per frame and this document had never handed over.
     * 15: a row can carry a record's `list_id`, `anchor` and
     * `batch_index`, written by wz_dissect_live_fields_where alone.
     * 16: a `packet` row can be a DECLINED one, over an lz4 batch
     * this build cannot open.
     * 17: the tree gains the `kind` word `zid`. A field named `zid`
     * is an identity: `value` is zenoh's spelling of it (the bytes reversed, a
     * leading zero nibble dropped) and the span still names the raw wire bytes.
     * A switch on `kind` written against the eight earlier words is no longer
     * exhaustive.
     * 18: an IPv6 `addr` on a flow object changes SPELLING under
     * its stationary key, as in the census: RFC 5952's text (`::1`) where it
     * was eight hex groups with no `::`. No key, family or word moves; the
     * number is the whole notice.
     * 19: every row a live door writes gains `seq`, and the since door's
     * document gains a top-level `window` with `after_seq` and `through_seq`.
     * Four keys, no word and no removal; a capture door writes none of them.
     * 20: every endpoint of every flow object gains `family`, as in the
     * census: `ipv4` or `ipv6` on a TCP or UDP link and `null` off one. One
     * key and one word set, a passenger; nothing retires.
     * 21: a row's `l2` object gains its place in the frame, `frame_offset`
     * and `length` (the Ethernet II header proper, no VLAN tag). One new key
     * name, `length`; no word moves; nothing retires.
     * 22: a flow's `context` gains `version`, the protocol version the
     * handshake announced (`null` before any Init), and each record of a
     * completed chain under `above_transport.carried` gains the
     * `payload_decode` a row's own message carries. One new key name; no word
     * moves; nothing retires.
     * 23: a `uint` value beyond 2^53 - 1 is a decimal string (see the census).
     * 24: every `carried` entry gains `keyexpr_id`, the numeric id an
     * unresolved reference named (`null` when the key resolved or none was
     * referenced). One new key name; no word moves; nothing retires.
     * 25: a flow gains `halves`, one entry per direction (`a`, then `b`) with
     * `lease_ms`, `last_seen_ts_ns`, `close_seen`, `fin_seen` and `rst_seen`.
     * Six new key names; no word moves; nothing retires.
     * 26: a flow whose handshake was never observed no longer reads as
     * negotiated: `context.negotiated` is `true` once BOTH Inits were seen and
     * the three capabilities are `null` before that, where a flow that began at
     * its `Close` said `true` for all four. VALUES move under stationary keys;
     * no key name moves; nothing retires.
     * 27: a `selected` cell reads the selector's word on a `Request`, a
     * `ResponseFinal` and a del in a `Push` or a `Reply`, rows that read
     * `unjudged` under every selector. A value moved under stationary keys.
     * 28: every `carried` entry gains `payload` (its slot's range, the
     * encoding the sample carried, and whether the range is an SHM
     * descriptor; `null` for a message with no slot), a decode names the rule
     * that won as `matched_rule`, and each decoded field gains `depth` and
     * `parent`. Eight new key names; no word moves; nothing retires.
     * 29: `context.qos` reads `true` for a session whose Inits offered QoS as
     * the z64 `QoSLink`, which it read `false`; a `QoSLink` of body 0 is
     * upstream's NoQoS and reads `false`. A value moved under a stationary
     * key.
     * 30: a `DeclareKeyExpr`'s key expression carries no `mapping` node (its
     * header has no M bit), and the `carried` entry of a `Declare` resolves a
     * non-zero scope the way the table binds it. A node and values move under
     * stationary keys; no key name moves; nothing retires.
     * 31: `halves[].last_seen_ts_ns` is the instant of the packet that carried
     * the first byte of the direction's last record, with every nanosecond the
     * capture recorded; a clock term judges a row at that instant; and a
     * stream flow's `messages` come out in capture order (the packet of each
     * row's first byte, then its place in it) where they came out in the order
     * the session decoded them. Values and an order move under stationary
     * keys; no key name moves; nothing retires.
     * 32: a flow whose capture holds no InitAck (`context.sn_mask` is `null`)
     * has its fragment chains followed on steps of plain `+1`: its Fragments
     * read `fragment` and `reassembled` with a `chain`, where they read
     * `fragment_without_resolution` with `chain` `null`; a step only the ring
     * could judge ends the chain with `chain.reason` `unresolvable`, a new word
     * of the `reason` family. `sn.verdict` is unchanged. Values move under
     * stationary keys; no key name moves; nothing retires.
     * 33: every `carried` entry gains `body`, right after `message`: the name of
     * the branch of the message's tree that carries its own `mid` (`put`,
     * `del`, `query`, `reply`, `err` or one of the nine declarations), `null`
     * for a message with none. A key arrives and a `body` family is declared;
     * nothing retires.
     * 34: an entry of a key a profile rule covers gains `e2e`, the end-to-end
     * verdict of the `Push` frame (CRC, length facts, counter and timeout,
     * the slot it was judged in), and a `counter_reason` family is declared.
     * The block is ABSENT from every entry no profile rule covers. Keys arrive;
     * nothing retires.
     * 35: the `e2e` block gains what a frame was judged AGAINST
     * (`previous_counter`, `first`, `counter_step`, `max_gap`, `timeout_ms`)
     * and `unopened_reason`, a closed word beside `why` on a block that is not
     * a frame, declared as a discriminant family (the word
     * `payload_shorter_than_header` brings `payload_bytes`). Keys arrive and
     * a family is declared; nothing retires.
     * 36: the `since` document gains `revised`, the rows at or below the cursor
     * whose digest moved since the last call, written again whole; it is
     * empty when the capture only grew. A key arrives; nothing retires.
     * 37: every `carried` entry gains `closes`: for a `ResponseFinal` the request it
     * closed (`request_kind`, `request_seq`, `request_record`, all null when the
     * capture does not hold it), `null` for any other entry. Keys arrive and a
     * `request_kind` family is declared; nothing retires.
     * 38: `chain.chain_id` of a trimmed list is counted from the first message the
     * list EVER held, so a front trim renumbers nothing. A value moves; no key
     * arrives and nothing retires.
     * 39: `dropped_by_limits.caps` gains `frames_total`, the ceiling over every
     * flow. A key arrives; nothing retires.
     * 40: every row is judged (a row with no record answers a record term as an
     * absent field) and every flow object carries `list_id`. Values move; no
     * key arrives and nothing retires.
     * 41: every flow object carries `zenoh` (proven, unproven, foreign_version,
     * mixed), and an Init or a Join of another protocol version is not read past
     * its version byte. A key arrives and a family is declared; nothing
     * retires.
     * 42: every flow object carries `unit_readings`, how its framing units read
     * (`explained`, `residual`, `undecoded`, each `units` and `bytes`). Keys
     * arrive; nothing retires.
     * 43: `zenoh` is a sequential test's verdict (yes, no, undecided), and
     * every flow object carries `announced_version` and `zenoh_evidence`.
     * Values move, keys arrive and families are declared; nothing retires.
     * 44: every half carries `batch_header` (absent, negotiated, inferred), and
     * a capture with no Init reads a compressed session's batches headed.
     * A key arrives and a family is declared; nothing retires.
     * 45: every context and every half carries `parameters`, each value
     * beside its basis (stated, inferred, conflicting, absent), and the
     * compression entry its evidence. Keys arrive and a family is declared;
     * nothing retires.
     * 46: model 2 of the zenoh test: two sums (`log2_lr_no_millibits`, each
     * check's `no_millibits`), the `stream_framing` check and the `measured`
     * basis. Keys arrive and words move; nothing retires.
     * 47: `sn_mask` and `batch_size` gain `at_least`, the floor the bytes put
     * under a value nothing states, and `evidence` where they contradict the
     * handshake. Keys arrive; nothing retires.
     * 48: on a link with no handshake a sender's `Join` states the ring and
     * the start its SNs are judged on. Values move under stationary keys.
     * 49: model 3 of the zenoh test: the word latched at the first crossing,
     * `crossed_at_packet` and the extremes of the two sums. Keys arrive and
     * words move; nothing retires.
     * 50: model 4 of the zenoh test: the `wire_front` check, whose zenoh
     * side is `derived`. Words move; no key moves.
     * 51: a response's `answers` (the request it answered, and the round
     * trip on the first reply) and a final's `completion_ns`. Keys arrive;
     * nothing retires.
     * 52: a reply or a final that arrived in fragments carries the same
     * pairing. Values move under stationary keys.
     * 53: model 5 of the zenoh test: `wire_front` on stream chains and on
     * the network ids, and `version_header`'s zenoh side derived. Values and
     * words move under stationary keys.
     * 54: model 6: `wire_front` on a WebSocket message's first byte. Values
     * move under stationary keys.
     * 55: every `carried` entry's `payload_size`, the census's size of the
     * message's payload. Keys arrive and a family is declared; nothing
     * retires.
     * 56: every field object's `selector_path`, the name a selector gives
     * the node, and a record a Frame carried judged inside that Frame. A key
     * arrives and the `kind` shapes move; nothing retires.
     * 57: a decoded payload block's `typed` and `schema`, and each of its
     * fields' `type`, `typed_value` and `enum_number`: a payload read by the
     * types its declared .proto files give it. Keys arrive and the `state`
     * shapes move; nothing retires.
     * 58: every `carried` entry's `keyexpr_suffix`, the suffix an unresolved
     * reference wrote after its id. A key arrives; nothing retires.
     * 59: a `carried` entry's `segment` block, the verdict on a piece of a
     * message its sender split (declared by a segment profile), and the
     * payload state `segment_piece`. Keys arrive and the `state` shapes move;
     * nothing retires.
     * 60: four keys the document already wrote are declared (a datagram
     * flow's `disagreements` group: `count`, and `named` with an `at` and a
     * `why`). Nothing written moves.
     * 61: every `carried` entry's `keyexpr_source` (`wire`, `fixed_id` for a
     * key the declarations fixed for an id the wire never declared, or null).
     * A key arrives; on a fixed id's entry `keyexpr` moves from null to the
     * fixed key. Nothing retires.
     * 62: a row's `chain` gains `index`, `offset` and `length` (where the
     * fragment's bytes went in the joined buffer) and, on an abort,
     * `expected_sn`, `received_sn`, `held_fragments` and `held_bytes`. Keys
     * arrive; nothing retires.
     * 63: every flow's `ended_chains`, the fragment chains that ended without
     * being reassembled, by `chain_id`, with how they ended and what they held.
     * Keys arrive; nothing retires.
     * 64: a walked row's `transport_header` and `unnamed_extensions`, a
     * `carried` entry's `declared_id` and `timestamp_ntp64`, and a `payload`'s
     * `span_of` (the node its range is the span of). Keys arrive; nothing
     * retires.
     * 65: every `carried` entry's `keyexpr_carriage` (`whole_key`, `id`,
     * `id_and_suffix`, or null), how the wire carried the key, resolved or
     * not. A key arrives; nothing retires.
     * 66: a reply carrying a put is read as a published sample is, its
     * pieces joined per query, and every opened `e2e` block gains
     * `unjudged_reason` (`reply`, `sender_unknown`, or null); a final's entry
     * gains `ended_transfers` and an ended transfer `ended_by`. Keys arrive;
     * nothing retires.
     * 67: a payload whose encoding's schema is not UTF-8 carries the schema as
     * `schema_hex` (its bytes in lowercase hex) and leaves it out of the
     * `encoding` string. A key arrives; nothing retires.
     * 68: model 7 of the zenoh test: a Frame's records end where the
     * batch's next transport message begins, a record that does not decode
     * fails the batch, and the parameters the corpus gives under that
     * reading. Values move under stationary keys.
     * 69: a row's `chain` gains `displaced` (`superseded`, `evicted`, or
     * null), the router's word for the other chain the fragment ended; a
     * restart that is its whole chain no longer joins the chain it stranded.
     * A key and a family arrive; nothing retires.
     * 70: each of a flow's `halves` gains `initial_sn`, the origin its
     * `Open` announced, and `initial_sn_derivation` (`derived`,
     * `not_derived`, or null), whether it is zenoh's derivation over the two
     * zids. Two keys and a family arrive; nothing retires.
     * 71: a record's `e2e` block is the payload plane's judgement, in capture
     * order over the whole capture; a slot over two flows reads each frame
     * against the one the tap took before it. Values move under stationary
     * keys.
     * 72: an Interest's restricted key is read in the table bit 6 of its
     * options byte names; it was always read in the sender's. Values move
     * under stationary keys.
     * 73: each flow gains `foreign_zenoh`, whether the flow is zenoh of a
     * version this library does not read, with `recognized_by` and its
     * `witnesses`. Four keys and two families arrive; nothing retires.
     * 74: each context gains `shm`, the handshake's shared memory message by
     * message and how each Open's extension was encoded. Six keys and two
     * families arrive; nothing retires.
     * 75: a reply pairs with its request across a named session's links.
     * Values move under stationary keys.
     * 76: each flow gains `icmp_errors` and the document `membership`, the
     * ICMP, ICMPv6, IGMP and MLD messages about the capture's flows and
     * groups. Nine keys and two families arrive; nothing retires.
     * 77: each flow gains `network`, its IP headers' and frames' facts per
     * direction, and the document `capture_interfaces`. Twenty-three keys
     * arrive; no family.
     * 78: each flow gains `tcp`, its connection's attempts, windows,
     * acknowledgements and retransmissions, `null` for a flow that is not
     * TCP. Thirty keys and two families arrive; nothing retires.
     * 79: each flow gains `handshake`, what its TLS, WebSocket or QUIC
     * handshake said, `null` for a flow that carried none. Twenty-three keys
     * and three families arrive; nothing retires.
     * 80: the document gains `dns`, the capture's name lookups and what
     * answered them. Eighteen keys and two families arrive; nothing
     * retires.
     * 81: each row gains `packet_comments` and each capture interface
     * `comments`, the pcapng comments of the packet holding the row's first
     * byte and of the interface. Four keys arrive; no family.
     * 82: a decoding that applied a format gains `chosen_by` and
     * `encoding_schema`: whether a rule or the sample's declared encoding
     * chose it. Two keys and one family arrive; a json or cbor decoding is
     * now typed.
     * 83: `dropped_by_limits.caps` gains `chain_bytes`. A key arrives;
     * nothing retires.
     * 84: a `decoded` payload block gains `type_hash`, the ROS type hash of
     * a `cdr` rule's type and `null` otherwise. A key arrives; nothing
     * retires.
     * 85: every flow gains `unrowed_comments`, the comments of its packets
     * that begin no row. A key arrives; nothing retires.
     * 86: `dropped_by_limits.caps` gains `stream_bytes_total`. A key arrives;
     * nothing retires.
     * 87: each TCP direction gains `send_bursts`, its new data segments and
     * bytes per round trip after an idle. Seven keys arrive; nothing
     * retires.
     * 88: a response's `answers` gains `since_request_ns`, the request to
     * that response on every paired response. A key arrives; nothing
     * retires.
     * 89: every `carried` entry gains `keyexpr_wire_id`,
     * `keyexpr_wire_suffix` and `keyexpr_mapping` (`sender`, `receiver`,
     * or null), the `WireExpr` as written, resolved or not. Three keys
     * arrive; nothing retires.
     * 90: a row's `sn` gains `hole`, `filled_sn` and `hole_remaining`, and
     * `sn.verdict` the word `reordered`, a late frame into a gap's hole.
     * Keys and a word arrive; nothing retires.
     * 91: `capture_interfaces` lists a classic pcap's file headers too, and
     * each entry gains `section_first_packet`, the packet its section
     * begins at. A key arrives; nothing retires.
     * 92: each TCP direction gains `folded_copies`, the segments read
     * again off another capture interface, counted there and as no
     * retransmission. A key arrives; nothing retires.
     * 93: each TCP direction gains `copies_given_up`, the segments it gave
     * up remembering while a copy of them could still be read off another
     * interface. A key arrives; nothing retires.
     * 94: each `network` direction gains `vlan_ids_more` and
     * `interface_ids_more`, each list's own overflow beside their union
     * `ids_more`. Keys arrive; nothing retires.
     * 95: `ids_more` is announced for retirement; 96 drops it.
     * 97: a flow of a since-document may be written as its `list_id`,
     * `head_unchanged`, `messages` and the counts, when asked to leave
     * out the heads a consumer holds. A key arrives; nothing retires.
     * 98: a TCP retransmission gains the kind `probe`, `since_sent_ns`
     * and `dsack`, and each direction `dsacked`. Keys and a word
     * arrive; nothing retires.
     * 99: a row's `first_byte` gains `section` and `interface_id`, the
     * capture interface its packet was read off. A key arrives; nothing
     * retires.
     * 100: a `carried` entry under a key bound to a channel of a transfer
     * gains `transfer_message`. Keys and words arrive; nothing retires.
     * 101: a transfer `role` widens by `key` and `version`. No key
     * arrives; nothing retires.
     * 102: a `transfer_message` gains `id_count`, `id_sender`,
     * `answered_as`, `offer_seen` and its transfer's target key. Keys and
     * words arrive; nothing retires.
     * 103: a `segment` and a `transfer_message` gain `begun`, and the
     * second `transfer_row`. Keys arrive; nothing retires.
     * 104: `dropped_by_limits` gains `bodies` and `body_bytes`, and a row
     * with no walk `declined_by`. Keys arrive; nothing retires.
     * 105: a value of a payload read under a limit gains `cut`, beside its
     * `whole_bytes`. A key arrives; nothing retires.
     * 106: `keyexpr_cause` gains `declaration_let_go`. A word arrives;
     * nothing retires. */
    revisioned[2].revision = 106;
    revisioned[2].doc = NULL;
    rc = wz_dissect_pcap_fields(pcap, sizeof pcap, 0, &revisioned[2].doc);
    CHECK(rc == WZ_DISSECT_OK, "fields rc=%d", rc);
    revisioned[3].name = "readable_surfaces";
    /* R2175 (item 552) -- 3 when it gained `value_families`: which keys carry a
     * closed vocabulary and what it is, so a consumer can ASK rather than
     * discover a widened set as a switch fallthrough.
     * R2184 (item 556) -- 4 when those rows gained `carries`, and `word` /
     * `shapes` under it: which keys arrive beside each word, or `null` when the
     * word decides none.
     * 5 when it gained `payload_formats`: the names of the payload formats this
     * build decodes without a declared layout. An addition; nothing retires.
     * 6 when the function list took the key `functions`, its old key carrying
     * the same rows once more as it retires. */
    revisioned[3].revision = 6;
    revisioned[3].doc = NULL;
    rc = wz_dissect_readable_surfaces(&revisioned[3].doc);
    CHECK(rc == WZ_DISSECT_OK, "surfaces rc=%d", rc);
    /* (ABI 23) -- built by a door that takes a handle, so it comes from one; an
     * empty handle still answers, which is the cheapest way to hold the
     * document's opening to the revision this consumer was written against. */
    revisioned[4].name = "retention";
    /* 2: the retention counters follow the integer line (see the census).
     * 3: `oldest_ts_ns` keeps every nanosecond the capture recorded and is
     * the instant of the packet that carried the oldest message's first
     * byte; a precision and a value move under a stationary key.
     * 4: `dropped_by_limits.caps` gains `frames_total`, the ceiling over every
     * flow. A key arrives; nothing retires.
     * 5: `dropped_by_limits.caps` gains `chain_bytes`. A key arrives; nothing
     * retires.
     * 6: `dropped_by_limits.caps` gains `stream_bytes_total`. A key arrives;
     * nothing retires.
     * 7: `released_with_containers`, what went with the containers a handle
     * was told are gone. A group arrives; nothing retires.
     * 8: that group gains `segments`, `segment_bytes`, `records`,
     * `stream_bytes` and `plaintext_bytes`, what went with them that is not a
     * message. Keys arrive; nothing retires.
     * 9: `dropped_by_limits` gains `bodies` and `body_bytes`. Keys arrive;
     * nothing retires.
     * 10: `body_bytes` counts what a message leaves when its body goes, and a
     * declaration. A value moves under a stationary key; nothing retires.
     * 11: it counts the keys that messages no longer held declared. A value
     * moves under a stationary key; nothing retires. */
    revisioned[4].revision = 11;
    revisioned[4].doc = NULL;
    {
        wz_dissect_live *retained = NULL;
        rc = wz_dissect_live_open(WZ_DISSECT_LIMITS_NONE, &retained);
        CHECK(rc == WZ_DISSECT_OK, "retention handle rc=%d", rc);
        rc = wz_dissect_live_retention(retained, &revisioned[4].doc);
        CHECK(rc == WZ_DISSECT_OK, "retention rc=%d", rc);
        wz_dissect_live_close(retained);
    }
    /* (ABI 24) -- the health document, from an empty handle for the same
     * reason: an empty handle still answers. */
    revisioned[5].name = "health";
    /* 2 when it gained `datagram_sequence`; 3 on the summary's move to 6, the
     * same `health` object; 4 on the summary's move to 7, `caps` gaining
     * `frames_total`; 5 on the summary's move to 8, `skips` gaining
     * `link_type_interfaces`; 6 on the summary's move to 10, `caps` gaining
     * `chain_bytes`; 7 on the summary's move to 11, `caps` gaining
     * `stream_bytes_total`; 8 on the summary's move to 12, the sequence
     * groups gaining `reordered`, `unfilled`, `pending` and `untracked`; 9 on
     * the summary's move to 13, `dropped_by_limits` gaining `bodies` and
     * `body_bytes`. */
    revisioned[5].revision = 9;
    revisioned[5].doc = NULL;
    {
        wz_dissect_live *healthy = NULL;
        rc = wz_dissect_live_open(WZ_DISSECT_LIMITS_NONE, &healthy);
        CHECK(rc == WZ_DISSECT_OK, "health handle rc=%d", rc);
        rc = wz_dissect_live_health(healthy, &revisioned[5].doc);
        CHECK(rc == WZ_DISSECT_OK, "health rc=%d", rc);
        wz_dissect_live_close(healthy);
    }
    /* (ABI 25) -- the .proto door's document. 1: the first revision a consumer
     * could read. 2: the text carries the schema files and its rule names the
     * root message; no key moves. Built from a one-message schema, which is
     * the cheapest way to hold the document's opening to the revision this
     * consumer was written against. */
    revisioned[6].name = "declarations_from_proto";
    revisioned[6].revision = 2;
    revisioned[6].doc = NULL;
    {
        static const char tiny[] = "syntax = \"proto3\"; message M { int32 a = 1; }";
        wz_dissect_proto_file one;
        one.name = "a.proto";
        one.text = (const unsigned char *)tiny;
        one.text_len = sizeof tiny - 1;
        rc = wz_dissect_declarations_from_proto("k", "M", &one, 1, 0,
                                                &revisioned[6].doc);
        CHECK(rc == WZ_DISSECT_OK, "from_proto document rc=%d", rc);
    }
    /* (ABI 26) -- the two protected-frame documents. 1: the first revision a
     * consumer could read. Each is built from the smallest profile there is,
     * which is the cheapest way to hold the document's opening to the revision
     * this consumer was written against. e2e_wrap is at 2 since its body could
     * be described (an `@body` member of the values text); e2e_open is at 3
     * since its header could be compared with expected values
     * (wz_dissect_e2e_open_expecting; at 2 its body could be read by its
     * schema), and the first open door writes that revision too. */
    revisioned[7].name = "e2e_wrap";
    revisioned[7].revision = 2;
    revisioned[7].doc = NULL;
    rc = wz_dissect_e2e_wrap(e2e_profile,
                             "{\"counter\":1,\"ident\":{\"hi\":0,\"lo\":0}}",
                             NULL, 0, &revisioned[7].doc);
    CHECK(rc == WZ_DISSECT_OK, "e2e_wrap document rc=%d", rc);
    revisioned[8].name = "e2e_open";
    revisioned[8].revision = 3;
    revisioned[8].doc = NULL;
    {
        static const unsigned char header_only[6] = {0, 0, 6, 1, 0, 255};
        rc = wz_dissect_e2e_open(e2e_profile, header_only, sizeof header_only,
                                 &revisioned[8].doc);
        CHECK(rc == WZ_DISSECT_OK, "e2e_open document rc=%d", rc);
    }
    /* (ABI 29) -- the value door's document. 1: the first revision a consumer
     * could read. Built from a one-message schema and an empty object, which is
     * the cheapest way to hold the document's opening to the revision this
     * consumer was written against. */
    revisioned[9].name = "proto_encode";
    revisioned[9].revision = 1;
    revisioned[9].doc = NULL;
    {
        static const char tiny[] = "syntax = \"proto3\"; message M { int32 a = 1; }";
        wz_dissect_proto_file one;
        one.name = "a.proto";
        one.text = (const unsigned char *)tiny;
        one.text_len = sizeof tiny - 1;
        rc = wz_dissect_proto_encode("M", &one, 1, 0, "{}", &revisioned[9].doc);
        CHECK(rc == WZ_DISSECT_OK, "proto_encode document rc=%d", rc);
    }
    /* (ABI 30) -- the transport build document. 1: the first revision a
     * consumer could read. 2: every layout row's `within` and `covered_by`.
     * Built from a KeepAlive, the smallest message there is. */
    revisioned[10].name = "transport_build";
    revisioned[10].revision = 2;
    revisioned[10].doc = NULL;
    rc = wz_dissect_transport_build("{\"message\":\"keep_alive\"}",
                                    WZ_DISSECT_FRAMING_DATAGRAM,
                                    &revisioned[10].doc);
    CHECK(rc == WZ_DISSECT_OK, "transport_build document rc=%d", rc);
    /* (ABI 32) -- the layout document of a unit already held. 1: the first
     * revision a consumer could read. 2: a protected frame's rows under a
     * profile (ABI 56), the two row keys, `checksum` and `big_endian`. Built
     * from a KeepAlive, the smallest message there is, as the build document
     * above is. */
    revisioned[11].name = "transport_layout";
    revisioned[11].revision = 2;
    revisioned[11].doc = NULL;
    {
        static const unsigned char keepalive_unit[1] = {0x04};
        rc = wz_dissect_transport_layout(keepalive_unit, sizeof keepalive_unit,
                                         WZ_DISSECT_FRAMING_DATAGRAM, NULL,
                                         &revisioned[11].doc);
        CHECK(rc == WZ_DISSECT_OK, "transport_layout document rc=%d", rc);
    }
    /* (ABI 33) -- the session table. 1: the first revision a consumer could
     * read. Built from a container that is not a capture, which is the cheapest
     * way to hold the document's opening to the revision this consumer was
     * written against: a refusal is the same document, under the same envelope.
     * 2: `dropped_by_limits.caps` gains `frames_total`, the ceiling over every
     * flow. A key arrives; nothing retires.
     * 3: every row and every flow of a row carries `zenoh`. A key arrives and a
     * family is declared; nothing retires.
     * 4: every row and every flow of a row carries `unit_readings`. Keys
     * arrive; nothing retires.
     * 5: `zenoh` is a sequential test's verdict, and every row and every flow
     * of a row carries `announced_version` and `zenoh_evidence`. Values move
     * and keys arrive; nothing retires.
     * 6: model 2 of the zenoh test: two sums (`log2_lr_no_millibits`, each
     * check's `no_millibits`), the `stream_framing` check and the `measured`
     * basis. `zenoh` keeps its words and its values move; nothing retires.
     * 7: model 3, as the field document's 49, and a row of a pair is a test
     * of its own over what its flows observed after each named the pair.
     * 8: model 4, as the field document's 50.
     * 9: model 5, as the field document's 53.
     * 10: model 6, as the field document's 54.
     * 11: every flow of a row carries `stream_anomalies` (per direction of a
     * TCP flow, null with `no_sequence` on any other link) and its own
     * `unstated`, and the document `evicted_stream_anomalies`. Keys arrive and
     * two families gain a word; nothing retires.
     * 12: `no_matching_key`, the reason a row's cells are unstated when key
     * material was handed in and named no secret of this flow's connection.
     * One family gains a word; nothing retires.
     * 13: every flow of a row carries `decryption` (what the decryption pass
     * made of a TLS or QUIC flow) and `key_source` (where the secrets that
     * opened it came from), and `reason` gains `not_encrypted`,
     * `not_yet_known` and `not_opened`. Keys and two families arrive, two
     * families gain words; nothing retires.
     * 14: model 7, as the field document's 68. No key moves.
     * 15: each flow gains `direction_basis`, what named its directions.
     * 16: `dropped_by_limits.caps` gains `chain_bytes`. Keys arrive; nothing
     * retires.
     * 17: `dropped_by_limits.caps` gains `stream_bytes_total`. A key arrives;
     * nothing retires.
     * 18: the since door's document: `window`, each row's `row_id` and
     * `change_seq`, and `gone`. Keys arrive; nothing retires.
     * 19: `dropped_by_limits` gains `bodies` and `body_bytes`. Keys arrive;
     * nothing retires. */
    revisioned[12].name = "session_table";
    revisioned[12].revision = 19;
    revisioned[12].doc = NULL;
    rc = wz_dissect_pcap_session_table((const unsigned char *)"not a capture", 13,
                                       WZ_DISSECT_LIMITS_NONE,
                                       &revisioned[12].doc);
    CHECK(rc == WZ_DISSECT_OK, "session_table document rc=%d", rc);
    /* (ABI 34) -- the three documents of the write doors, each at 1, the first
     * revision a consumer could read. Built from the cheapest input each door
     * answers: a refusal is the same document under the same envelope. */
    revisioned[13].name = "keyexpr_relate";
    revisioned[13].revision = 1;
    revisioned[13].doc = NULL;
    rc = wz_dissect_keyexpr_relate("demo/**", "demo/a", &revisioned[13].doc);
    CHECK(rc == WZ_DISSECT_OK, "keyexpr_relate document rc=%d", rc);
    revisioned[14].name = "declarations_match";
    revisioned[14].revision = 1;
    revisioned[14].doc = NULL;
    rc = wz_dissect_declarations_match("demo/**=protobuf", "demo/a",
                                       &revisioned[14].doc);
    CHECK(rc == WZ_DISSECT_OK, "declarations_match document rc=%d", rc);
    revisioned[15].name = "proto_message";
    /* 5: every field row gains `value_range` and `value_range_refusal`. Keys
     * arrive; nothing retires. */
    revisioned[15].revision = 5;
    revisioned[15].doc = NULL;
    {
        static const char one_text[] =
            "syntax = \"proto3\"; message M { int32 a = 1; }";
        wz_dissect_proto_file one;
        one.name = "a.proto";
        one.text = (const unsigned char *)one_text;
        one.text_len = sizeof one_text - 1;
        rc = wz_dissect_proto_describe("M", &one, 1, 0, &revisioned[15].doc);
    }
    CHECK(rc == WZ_DISSECT_OK, "proto_message document rc=%d", rc);
    /* (ABI 35) -- the binder's verdict, at 1. A selector with no node term and
     * no table is the cheapest input it answers; the same envelope opens a
     * refusal.
     * 2: the rule binder's three refusals join; no key moves. */
    revisioned[16].name = "selector_bind";
    revisioned[16].revision = 2;
    revisioned[16].doc = NULL;
    rc = wz_dissect_selector_bind("kind == put", NULL, &revisioned[16].doc);
    CHECK(rc == WZ_DISSECT_OK, "selector_bind document rc=%d", rc);
    /* (ABI 60) -- the zone binder writes the binder's document, with the
     * caller's offset after a `time` literal that carries none, and refuses an
     * offset no zone has with no string. */
    {
        char *zoned = NULL;
        rc = wz_dissect_selector_bind_in_zone("time > 12:04", NULL, 540, &zoned);
        CHECK(rc == WZ_DISSECT_OK && zoned != NULL, "selector_bind_in_zone rc=%d", rc);
        if (zoned != NULL) {
            CHECK(strncmp(zoned, "{\"document\":{\"name\":\"selector_bind\",\"revision\":2},",
                          strlen("{\"document\":{\"name\":\"selector_bind\",\"revision\":2},")) ==
                      0,
                  "the zone binder writes the binder's document: %s", zoned);
            CHECK(strstr(zoned, "\"selector\":\"time > 12:04+09:00\"") != NULL,
                  "the offset is not written after the literal: %s", zoned);
            wz_dissect_string_free(zoned);
        }
        zoned = NULL;
        rc = wz_dissect_selector_bind_in_zone("time > 12:04", NULL, 1440, &zoned);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && zoned == NULL,
              "an offset past 23:59 rc=%d", rc);
        rc = wz_dissect_selector_bind_in_zone(NULL, NULL, 0, &zoned);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && zoned == NULL,
              "a null selector rc=%d", rc);
    }
    /* (ABI 65) -- the rule binder writes the offset in force onto a date, the
     * rule onto a clock time, refuses a date the clock skips with its span, and
     * refuses a null with no string. */
    {
        static const char cet[] = "CET-1CEST,M3.5.0,M10.5.0/3";
        char *ruled = NULL;
        rc = wz_dissect_selector_bind_in_tz("time > 2026-07-15T12:00", NULL, cet, &ruled);
        CHECK(rc == WZ_DISSECT_OK && ruled != NULL, "selector_bind_in_tz rc=%d", rc);
        if (ruled != NULL) {
            CHECK(strstr(ruled, "\"selector\":\"time > 2026-07-15T12:00+02:00\"") != NULL,
                  "the summer offset is not written after the date: %s", ruled);
            wz_dissect_string_free(ruled);
        }
        ruled = NULL;
        rc = wz_dissect_selector_bind_in_tz("time > 12:04", NULL, cet, &ruled);
        CHECK(rc == WZ_DISSECT_OK && ruled != NULL, "selector_bind_in_tz clock rc=%d", rc);
        if (ruled != NULL) {
            CHECK(strstr(ruled, "12:04[CET-1CEST,M3.5.0,M10.5.0/3]") != NULL,
                  "the rule is not written onto the clock time: %s", ruled);
            wz_dissect_string_free(ruled);
        }
        ruled = NULL;
        rc = wz_dissect_selector_bind_in_tz("time > 2026-03-29T02:30", NULL, cet, &ruled);
        CHECK(rc == WZ_DISSECT_OK && ruled != NULL, "selector_bind_in_tz skipped rc=%d", rc);
        if (ruled != NULL) {
            CHECK(strstr(ruled, "\"refusal\":\"skipped_time\"") != NULL &&
                      strstr(ruled, "\"start\":7,\"end\":23") != NULL,
                  "a skipped date is not refused at its span: %s", ruled);
            wz_dissect_string_free(ruled);
        }
        ruled = NULL;
        rc = wz_dissect_selector_bind_in_tz("time > 12:04", NULL, NULL, &ruled);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && ruled == NULL, "a null rule rc=%d", rc);
    }
    /* (ABI 36) -- the message list, at 1: the cheapest input it answers is one
     * file with one message. */
    revisioned[17].name = "proto_message_list";
    revisioned[17].revision = 1;
    revisioned[17].doc = NULL;
    {
        static const char one_text[] =
            "syntax = \"proto3\"; message M { int32 a = 1; }";
        wz_dissect_proto_file one;
        one.name = "a.proto";
        one.text = (const unsigned char *)one_text;
        one.text_len = sizeof one_text - 1;
        rc = wz_dissect_proto_messages(&one, 1, &revisioned[17].doc);
    }
    CHECK(rc == WZ_DISSECT_OK, "proto_message_list document rc=%d", rc);
    /* (ABI 38) -- the since document, at 3: an empty handle still answers, the
     * cheapest way to hold the document's opening to the revision this
     * consumer was written against.
     * 2: its `window` gains `continued`, whether the call found the selector's
     * memory or began it. A key arrives; nothing retires.
     * 3: `dropped_by_limits.caps` gains `frames_total`, the ceiling over every
     * flow. A key arrives; nothing retires.
     * 4: every row is judged. Values move; no key arrives.
     * 5: a query reply carrying a put is read as a published sample is (its
     * CRC judged, its counter and timeout not). Values move; no key arrives.
     * 6: `dropped_by_limits.caps` gains `chain_bytes`. A key arrives; nothing
     * retires.
     * 7: `dropped_by_limits.caps` gains `stream_bytes_total`. A key arrives;
     * nothing retires.
     * 8: `dropped_by_limits` gains `bodies` and `body_bytes`, and an
     * `undecided` row `undecided_by` where its body was let go of. Keys
     * arrive; nothing retires. */
    revisioned[18].name = "selection_since";
    revisioned[18].revision = 8;
    revisioned[18].doc = NULL;
    {
        wz_dissect_live *quiet = NULL;
        rc = wz_dissect_live_open(WZ_DISSECT_LIMITS_NONE, &quiet);
        CHECK(rc == WZ_DISSECT_OK, "since handle rc=%d", rc);
        rc = wz_dissect_live_selection_since(quiet, "bytes >= 0", 0,
                                             &revisioned[18].doc);
        CHECK(rc == WZ_DISSECT_OK, "selection_since document rc=%d", rc);
        wz_dissect_live_close(quiet);
    }
    /* (ABI 44) -- the field list, at 4: it takes no input at all. 2: the row's
     * facts join the fixed fields. 3: `zenoh`, the flow's word, joins them.
     * 4: its words become the sequential test's three. */
    revisioned[19].name = "selector_fields";
    /* 5: `renamed`, the renames of published paths, joined; empty here.
     * 6: the end-to-end judge's four fields join the fixed fields; no key
     * moves.
     * 7: `row`, the row's place in the documents, joins them; no key moves.
     * 8: `zids` and `session` join them, and `time` and the intervals read
     * dates, clock times and units; no key moves.
     * 9: an omitted queryable_info is shown as its default, with the path
     * `from_default`; no key moves.
     * 10: `iface` and `iface.all`, the capture interfaces, join the fixed
     * fields; no key moves.
     * 11: `time` reads a fraction to nine places and `iface` the interface
     * of the row's packet; no key moves. */
    revisioned[19].revision = 11;
    revisioned[19].doc = NULL;
    rc = wz_dissect_selector_fields(&revisioned[19].doc);
    CHECK(rc == WZ_DISSECT_OK, "selector_fields document rc=%d", rc);
    /* What a consumer completes against is IN it: a fixed field with its
     * words, and a label path with its kind and closed words. This library is
     * built with the pattern engine, so the list says so and the text fields
     * offer `matches`. */
    CHECK(strstr(revisioned[19].doc, "\"matches\":true") != NULL,
          "the build's pattern engine is not reported: %.200s",
          revisioned[19].doc);
    CHECK(strstr(revisioned[19].doc,
                 "{\"name\":\"kind\",\"operators\":[\"==\",\"!=\",\"in\"],"
                 "\"words\":[\"put\",\"del\",\"query\",\"reply\",\"err\"]}") != NULL,
          "the kind field and its words are missing");
    CHECK(strstr(revisioned[19].doc,
                 "{\"path\":\"Push.qos.priority\",\"kind\":\"label\",\"len\":false,"
                 "\"operators\":[\"==\",\"!=\",\"in\",\"contains\",\"matches\"],"
                 "\"words\":[\"Control\",") != NULL,
          "the QoS priority path and its words are missing");
    {
        /* A path the list names is a selector the doors take. */
        char *taken = NULL;
        rc = wz_dissect_selector_diagnose("qos.priority in {Data, DataHigh}",
                                          &taken);
        CHECK(rc == WZ_DISSECT_OK && taken != NULL &&
                  strstr(taken, "\"ok\":true") != NULL,
              "a listed path is refused: %s", taken ? taken : "(null)");
        /* The roles a colouring reads (revision 7): the lexer calls `in` and
         * the list's values words, and the parser says which is which. */
        CHECK(taken != NULL &&
                  strstr(taken, "{\"start\":0,\"end\":12,\"kind\":\"word\",\"role\":\"path\"}") !=
                      NULL &&
                  strstr(taken,
                         "{\"start\":13,\"end\":15,\"kind\":\"word\",\"role\":\"operator\"}") !=
                      NULL &&
                  strstr(taken,
                         "{\"start\":16,\"end\":17,\"kind\":\"open_brace\",\"role\":\"group\"}") !=
                      NULL &&
                  strstr(taken,
                         "{\"start\":23,\"end\":31,\"kind\":\"word\",\"role\":\"value\"}") != NULL,
              "the list's tokens carry the parser's roles: %s", taken ? taken : "(null)");
        wz_dissect_string_free(taken);
    }

    /* (ABI 51) -- WHAT A HANDLE HOLDS IN MEMORY, from an empty handle for the
     * reason the retention document is: an empty handle still answers, and the
     * opening is what this consumer pins. 1: the first revision a consumer could
     * read. The document says what it counts (`scope`), in what unit, and the
     * sum, so a program that budgets by it reads three words before any group.
     * 2: `quic_packets`, the QUIC packets a handle keeps for a key that has not
     * arrived. 3: `values`, what the values doors keep between calls, and
     * `e2e`, what the handle's judge of the end-to-end frames keeps.
     * 4: `payload_room`, the buffer a payload that came in pieces is put
     * together in. A key arrives; nothing retires. */
    revisioned[20].name = "memory";
    revisioned[20].revision = 4;
    revisioned[20].doc = NULL;
    {
        wz_dissect_live *kept = NULL;
        char *refused = NULL;
        rc = wz_dissect_live_open(WZ_DISSECT_LIMITS_NONE, &kept);
        CHECK(rc == WZ_DISSECT_OK, "memory handle rc=%d", rc);
        rc = wz_dissect_live_memory(kept, &revisioned[20].doc);
        CHECK(rc == WZ_DISSECT_OK && revisioned[20].doc != NULL,
              "memory rc=%d", rc);
        CHECK(strstr(revisioned[20].doc, "\"unit\":\"bytes\",\"scope\":\"rows\","
                                         "\"total\":") != NULL,
              "the memory document says what it counts and in what unit: %s",
              revisioned[20].doc);
        CHECK(strstr(revisioned[20].doc, "\"lists\":{\"rows\":0,") != NULL,
              "an empty handle holds no row: %s", revisioned[20].doc);
        rc = wz_dissect_live_memory(NULL, &refused);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && refused == NULL,
              "null handle memory rc=%d", rc);
        rc = wz_dissect_live_memory(kept, NULL);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG, "null out memory rc=%d", rc);
        wz_dissect_live_close(kept);
    }
    /* (ABI 72) -- the transfers a declaration text describes, at 1.
     * 2: a `role` widens by `key` and `version`, with the field document's
     * 101. No key arrives; nothing retires.
     * 3: a receiver gains `ended_as`, `reopened` and `offer_seen`, which the
     * row gains too. Keys and words arrive; nothing retires.
     * 4: `ended_as` widens by `not_received`. No key arrives; nothing retires.
     * 5: a row gains `transfer_row`. A key arrives; nothing retires.
     * 6: `dropped_by_limits` gains `bodies` and `body_bytes`. Keys arrive;
     * nothing retires. */
    revisioned[22].name = "transfers";
    revisioned[22].revision = 6;
    revisioned[22].doc = NULL;
    rc = wz_dissect_pcap_transfers(pcap, sizeof pcap, "", WZ_DISSECT_LIMITS_NONE,
                                   NULL, 0, &revisioned[22].doc);
    CHECK(rc == WZ_DISSECT_OK && revisioned[22].doc != NULL, "transfers rc=%d", rc);
    CHECK(strstr(revisioned[22].doc, "\"transfers\":[],\"let_go\":0,") != NULL,
          "a text that describes no transfer gives no row: %s", revisioned[22].doc);
    {
        wz_dissect_live *moving = NULL;
        char *since = NULL;
        rc = wz_dissect_live_open(WZ_DISSECT_LIMITS_NONE, &moving);
        CHECK(rc == WZ_DISSECT_OK, "transfers handle rc=%d", rc);
        rc = wz_dissect_live_transfers_since(moving, "", 0, &since);
        CHECK(rc == WZ_DISSECT_OK && since != NULL &&
                  strstr(since, "\"whole\":true},\"transfers\":[],\"gone\":[],") != NULL,
              "an empty handle has no transfer: %s", since ? since : "(null)");
        wz_dissect_string_free(since);
        since = NULL;
        rc = wz_dissect_live_transfers_since(moving, NULL, 0, &since);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && since == NULL,
              "null declarations rc=%d", rc);
        wz_dissect_live_close(moving);
    }
    /* (ABI 73) -- one text for many keys of a schema, at 1. */
    revisioned[23].name = "declarations_from_proto_many";
    revisioned[23].revision = 1;
    revisioned[23].doc = NULL;
    {
        static const char tiny[] = "syntax = \"proto3\"; message M { int32 a = 1; }";
        wz_dissect_proto_file one;
        one.name = "a.proto";
        one.text = (const unsigned char *)tiny;
        one.text_len = sizeof tiny - 1;
        rc = wz_dissect_declarations_from_proto_many(NULL, 0, &one, 1, 0,
                                                     &revisioned[23].doc);
        CHECK(rc == WZ_DISSECT_OK, "from_proto_many document rc=%d", rc);
    }
    /* (ABI 52) -- the sentence a node of the field document offers, at 1. The
     * node object is the one the field document above writes for a Frame's
     * `sn`, handed back as this consumer read it; the sentence is the
     * library's, so this file holds no quoting or tail rule of its own. */
    revisioned[21].name = "selector_term";
    revisioned[21].revision = 1;
    revisioned[21].doc = NULL;
    rc = wz_dissect_selector_term(
        "{\"name\":\"sn\",\"start\":1,\"end\":2,\"selector_path\":\"Frame.sn\","
        "\"kind\":\"uint\",\"value\":9}",
        WZ_DISSECT_TERM_ADD, "kind == put or kind == del",
        &revisioned[21].doc);
    CHECK(rc == WZ_DISSECT_OK, "selector_term document rc=%d", rc);
    CHECK(strstr(revisioned[21].doc,
                 "\"term\":\"Frame.sn == 9\",\"selector\":"
                 "\"(kind == put or kind == del) and Frame.sn == 9\"") != NULL,
          "the node's sentence, joined to the selector typed: %s",
          revisioned[21].doc);
    {
        /* The sentence is one the doors take. */
        char *taken = NULL;
        rc = wz_dissect_selector_diagnose("not Frame.sn == 9", &taken);
        CHECK(rc == WZ_DISSECT_OK && taken != NULL &&
                  strstr(taken, "\"ok\":true") != NULL,
              "an excluded sentence is refused: %s", taken ? taken : "(null)");
        wz_dissect_string_free(taken);
        char *refused = NULL;
        rc = wz_dissect_selector_term("{}", 3, NULL, &refused);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG && refused == NULL,
              "a verb outside the three rc=%d", rc);
    }

    /* R2182 -- THE ENVELOPE MAY CARRY MORE AFTER THE REVISION, and this loop
     * used to forbid it by ending the expected prefix with `}`.
     *
     * R2180 added `planes` INSIDE the envelope object, so the census opens
     * `{"document":{"name":"census","revision":5,"planes":[...]}` and this
     * check failed on the comma -- Layer C1bo, and the number beside it was
     * stale too, which is the same miss its own comment above records R2121
     * making. Two defects in one line: a revision that had moved, and a shape
     * that had grown a key.
     *
     * What is asserted instead is exactly the promise the header makes: the
     * document OPENS with its name and its revision, before any body a consumer
     * would have to parse to find them. The delimiter test is what keeps that
     * strict -- without it `revision:5` is a prefix of `revision:50`, so a
     * consumer would read a shape it has never seen as one it was written
     * against. */
    for (size_t i = 0; i < sizeof revisioned / sizeof revisioned[0]; i++) {
        char want[128];
        int n = snprintf(want, sizeof want,
                         "{\"document\":{\"name\":\"%s\",\"revision\":%u",
                         revisioned[i].name, revisioned[i].revision);
        CHECK(n > 0 && (size_t)n < sizeof want, "the expected prefix fits");
        /* The prefix decides FIRST: a document shorter than `want` must not be
         * indexed at its length, which is a read past the terminator. */
        int opens = strncmp(revisioned[i].doc, want, (size_t)n) == 0;
        char after = opens ? revisioned[i].doc[n] : '\0';
        CHECK(opens && (after == ',' || after == '}'),
              "the %s document must OPEN with its own revision so a consumer "
              "reads it before parsing the body: %s",
              revisioned[i].name, revisioned[i].doc);
        wz_dissect_string_free(revisioned[i].doc);
    }

    /* (ABI 35) -- A NODE NAME BOUND TO THE ZID IT STANDS FOR, driven from C the
     * way a consumer holding a list of named nodes does it: the table crosses as
     * text, the selector that comes back is the language's own, and a door never
     * sees a name. The refusal of a name the table lacks is a successful verdict
     * with a typed word and the byte span of the term, and a door handed the
     * unbound selector refuses it as a selector that does not compile. */
    {
        char *bound = NULL;
        char *unnamed = NULL;
        char *doc = NULL;
        rc = wz_dissect_selector_bind(
            "kind == put and node == \"front camera\"",
            "{\"front camera\":\"ff0eedd0c0b0a0908070605040302011\"}", &bound);
        CHECK(rc == WZ_DISSECT_OK, "selector_bind rc=%d", rc);
        CHECK(bound != NULL && strstr(bound, "\"ok\":true") != NULL &&
                  strstr(bound,
                         "\"selector\":\"kind == put and zid == "
                         "ff0eedd0c0b0a0908070605040302011\"") != NULL,
              "the name must come back as the zid it stands for: %s",
              bound ? bound : "(null)");
        wz_dissect_string_free(bound);

        rc = wz_dissect_selector_bind("node == radar", "{}", &unnamed);
        CHECK(rc == WZ_DISSECT_OK, "selector_bind (unknown name) rc=%d", rc);
        CHECK(unnamed != NULL && strstr(unnamed, "\"ok\":false") != NULL &&
                  strstr(unnamed, "\"refusal\":\"unknown_node\"") != NULL &&
                  strstr(unnamed, "\"name\":\"radar\"") != NULL &&
                  strstr(unnamed, "\"start\":0,\"end\":13") != NULL,
              "an unknown name is a typed refusal with its span: %s",
              unnamed ? unnamed : "(null)");
        wz_dissect_string_free(unnamed);

        rc = wz_dissect_pcap_census_where(pcap, sizeof pcap, "node == radar",
                                          &doc);
        CHECK(rc == WZ_DISSECT_ERR_SELECTOR && doc == NULL,
              "a door must refuse a selector that still holds a node name, "
              "not read it as a miss (rc=%d)", rc);
    }

    /* (ABI 36) -- THE MESSAGES OF A SCHEMA LISTED AND AN OPTION'S ORIGIN, driven
     * from C the way a consumer that lets a person pick a message does it: the
     * list needs no root, every full name it gives is a root the description
     * door takes, and an option says where it is defined. */
    {
        static const char main_text[] =
            "syntax = \"proto2\"; package m; import \"ext.proto\";\n"
            "message R { optional int32 a = 1 [(vendor.width) = 3, "
            "deprecated = true, (gone).x = 1]; message In { optional int32 b = 1; } }";
        static const char ext_text[] =
            "syntax = \"proto2\"; package vendor;\n"
            "import \"google/protobuf/descriptor.proto\";\n"
            "extend google.protobuf.FieldOptions { optional int32 width = 60000; }";
        static const char desc_text[] =
            "syntax = \"proto2\"; package google.protobuf;\n"
            "message FieldOptions { optional bool deprecated = 3; }";
        wz_dissect_proto_file schema[3];
        char *listed = NULL;
        char *described = NULL;
        schema[0].name = "m.proto";
        schema[0].text = (const unsigned char *)main_text;
        schema[0].text_len = sizeof main_text - 1;
        schema[1].name = "ext.proto";
        schema[1].text = (const unsigned char *)ext_text;
        schema[1].text_len = sizeof ext_text - 1;
        schema[2].name = "google/protobuf/descriptor.proto";
        schema[2].text = (const unsigned char *)desc_text;
        schema[2].text_len = sizeof desc_text - 1;

        rc = wz_dissect_proto_messages(schema, 3, &listed);
        CHECK(rc == WZ_DISSECT_OK, "proto_messages rc=%d", rc);
        CHECK(listed != NULL &&
                  strstr(listed, "\"full_name\":\"m.R.In\",\"file\":\"m.proto\","
                                 "\"file_index\":0,\"parent\":\"m.R\","
                                 "\"nested\":true") != NULL &&
                  strstr(listed, "\"full_name\":\"google.protobuf.FieldOptions\","
                                 "\"file\":\"google/protobuf/descriptor.proto\","
                                 "\"file_index\":2,\"parent\":null,"
                                 "\"nested\":false") != NULL,
              "the list must name a nested message with its parent and a "
              "message of a later file with its index: %s",
              listed ? listed : "(null)");
        wz_dissect_string_free(listed);

        rc = wz_dissect_proto_messages(NULL, 3, &listed);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG,
              "a null file list is the caller's bug (rc=%d)", rc);
        rc = wz_dissect_proto_messages(schema, 0, &listed);
        CHECK(rc == WZ_DISSECT_ERR_INVALID_ARG,
              "a count of zero is the caller's bug (rc=%d)", rc);

        rc = wz_dissect_proto_describe("m.R", schema, 3, 0, &described);
        CHECK(rc == WZ_DISSECT_OK, "describe for the origin rc=%d", rc);
        CHECK(described != NULL &&
                  strstr(described,
                         "\"origin\":{\"class\":\"extension\","
                         "\"name\":\"vendor.width\",\"package\":\"vendor\","
                         "\"file\":\"ext.proto\"}") != NULL &&
                  strstr(described,
                         "\"origin\":{\"class\":\"standard\",\"name\":null,"
                         "\"package\":null,\"file\":null}") != NULL &&
                  strstr(described,
                         "\"origin\":{\"class\":\"unresolved\",\"name\":null,"
                         "\"package\":null,\"file\":null}") != NULL,
              "an option must say where it is defined: %s",
              described ? described : "(null)");
        wz_dissect_string_free(described);
    }

    /* R2114 (open-debt item 237) -- A FORMAT THIS LIBRARY DOES NOT SHIP,
     * SUPPLIED FROM C AS TEXT.
     *
     * The division of labour is the one this file already keeps for the
     * payload seam above: the Rust side owns the claim that a described layout
     * decodes real bytes, because that needs a capture with a payload in it,
     * and this file owns that a LINKING consumer can get the description
     * across at all -- accepted here, refused by line when it is unreadable,
     * and diagnosed with no capture. No new symbol appears for any of it,
     * which is the point: the record crossed as data through a door that was
     * already there, so the header's "no callbacks run" is untouched. */
    {
        char *described = NULL;
        rc = wz_dissect_pcap_fields_with_payloads(
            pcap, sizeof pcap, 0,
            "#profile=tag:u8,rest_of_it:rest\ndemo/temp=profile", &described);
        CHECK(rc == WZ_DISSECT_OK, "described fields rc=%d", rc);
        CHECK(described != NULL, "OK came back with no string");
        wz_dissect_string_free(described);

        /* An unreadable layout is a DECLARATION refusal, not a bad capture --
         * the same code an unknown format name gets, because both are the
         * caller's text rather than the traffic. */
        described = NULL;
        rc = wz_dissect_pcap_fields_with_payloads(pcap, sizeof pcap, 0,
                                                  "#profile=tag:u24le",
                                                  &described);
        CHECK(rc == WZ_DISSECT_ERR_DECLARATION,
              "an unreadable layout must be its own refusal, got rc=%d", rc);
        CHECK(described == NULL, "a refused declaration handed back a string");

        /* And the diagnostic names WHICH line and WHY, sight unseen, which is
         * what a UI needs while an operator is still typing a layout. */
        char *verdict = NULL;
        rc = wz_dissect_declarations_diagnose("#profile=tag:u24le", &verdict);
        CHECK(rc == WZ_DISSECT_OK, "diagnose rc=%d", rc);
        CHECK(strstr(verdict, "\"ok\":false") != NULL &&
                  strstr(verdict, "u24le") != NULL,
              "a bad layout must be refused and named: %s", verdict);
        wz_dissect_string_free(verdict);
    }

    /* R2102 (ABI 11) -- the LIVE door, which is the one capability in this
     * header that is not a call over a buffer the caller already holds whole. */
    if (check_live_door() != 0) {
        return 1;
    }

    /* R2171 (ABI 13) -- and the door that joins the two halves, so a FROZEN
     * capture can drive the record door a live tap uses. */
    if (check_replay_door() != 0) {
        return 1;
    }

    /* R2373 (ABI 15) -- and the container that is still being WRITTEN, which
     * the replay door cannot serve: it hands back a new handle, and a growing
     * capture has no moment at which that is the right answer. */
    if (check_follow_door() != 0) {
        return 1;
    }

    /* (ABI 50) -- and both over a capture the caller LENDS the handle, which
     * keeps no copy of the TCP payloads in it. */
    if (check_lent_doors() != 0) {
        return 1;
    }

    /* (ABI 25) -- and a .proto schema turned into the declarations the doors
     * above take, so a consumer offering "add from file" never reads .proto. */
    if (check_proto_door() != 0) {
        return 1;
    }

    /* (ABI 29) -- and field values, as JSON, turned into the protobuf bytes of
     * that schema's message, so a consumer that sends never writes the wire
     * format itself. */
    if (check_proto_encode_door() != 0) {
        return 1;
    }

    /* (ABI 75) -- the same bytes, from a schema read once, around a buffer this
     * program lends. */
    if (check_proto_plan_doors() != 0) {
        return 1;
    }

    /* (ABI 34) -- and the three doors that let a consumer build and check a write
     * without reading a .proto or judging a key expression itself. */
    if (check_relate_match_describe_doors() != 0) {
        return 1;
    }

    /* (ABI 54) -- and a node's lifecycle answer read with no session library
     * linked, into the struct the participant's library fills. */
    if (check_lifecycle_door() != 0) {
        return 1;
    }

    /* (ABI 26) -- and a protected frame built and opened under a profile the
     * consumer passes as text, so it never carries the arithmetic itself. */
    if (check_e2e_doors() != 0) {
        return 1;
    }

    /* (ABI 30) -- and a transport message built from the fields the consumer
     * sets, whose report says where each of them sits. */
    if (check_transport_build_door() != 0) {
        return 1;
    }

    /* (ABI 32) -- and the same report for a unit the consumer already holds,
     * which is what a program that mutates captured frames asks. */
    if (check_transport_layout_door() != 0) {
        return 1;
    }

    /* (ABI 56) -- and the protected frame a carried message's payload holds,
     * under a profile, so a checksum is found by its row. */
    if (check_transport_layout_e2e_door() != 0) {
        return 1;
    }

    /* (ABI 33) -- and the capture read as sessions, from a container and from
     * a handle, one row per zid pair. */
    if (check_session_table_doors() != 0) {
        return 1;
    }

    /* (ABI 27) -- and ONE message read in the light of the session it came
     * out of, so a lowlatency session's data is not a blob of `Unknown`. */
    if (check_message_in_door() != 0) {
        return 1;
    }

    /* R2205 (ABI 14) -- and the BYTES under the description, which is the one
     * output of this library that is neither a document nor a scalar. */
    if (check_message_bytes_door() != 0) {
        return 1;
    }

    /* (ABI 38) -- and the verdict over the rows AFTER A CURSOR. */
    if (check_selection_since_door() != 0) {
        return 1;
    }

    /* (ABI 43) -- and the open that takes the two message ceilings. */
    if (check_open_bounded_door() != 0) {
        return 1;
    }

    /* (ABI 61) -- and the open that takes its options as a sized struct. */
    if (check_open_with_door() != 0) {
        return 1;
    }

    /* (ABI 63) -- and one capture read as two containers by one handle. */
    if (check_follow_next_door() != 0) {
        return 1;
    }

    /* (ABI 45) -- and the packets that carried the rows a selector picks. */
    if (check_selected_packets_door() != 0) {
        return 1;
    }

    /* (ABI 46) -- and every packet of one link type in a container. */
    if (check_packets_of_link_type_door() != 0) {
        return 1;
    }

    /* (ABI 47) -- and the Custom Options of those packets. */
    if (check_custom_options_door() != 0) {
        return 1;
    }

    /* (ABI 49) -- and the options of those packets that are for local use. */
    if (check_local_options_door() != 0) {
        return 1;
    }

    /* R2174 (open-debt item 551) -- A SELECTOR CARRYING NON-ASCII IS
     * DIAGNOSED, NOT FATAL.
     *
     * Here rather than only in the Rust tests because THE DIFFERENCE IS THE
     * WHOLE DEFECT. Inside the library the fault was a panic, which
     * `cargo test` catches and reports as a failure. Across this boundary it
     * could not even unwind -- a downstream consumer measured `fatal runtime
     * error: failed to initiate panic, error 5, aborting`, process exit 134,
     * with no return code to read and nothing to catch. The claim "it answers"
     * is only witnessed where a C caller stands.
     *
     * `wz_dissect_selector_diagnose` is the sharpest of the four doors that
     * reach the lexer: its own doc names its purpose as answering WHILE AN
     * OPERATOR IS TYPING, so in a GUI this was one keystroke killing the
     * application. If it regresses, THIS PROGRAM DIES rather than printing a
     * CHECK failure -- the correct shape for the fault, and why the lane reads
     * an exit status rather than only stdout. */
    {
        /* An unquoted Korean word, spelled in escapes so the fixture does not
         * depend on this file's own encoding surviving a tool: 로봇. */
        char *verdict = NULL;
        rc = wz_dissect_selector_diagnose("key == \xeb\xa1\x9c\xeb\xb4\x87", &verdict);
        CHECK(rc == WZ_DISSECT_OK, "a non-ASCII selector must be diagnosed, rc=%d", rc);
        CHECK(verdict != NULL, "OK came back with no verdict");
        CHECK(strstr(verdict, "\"ok\":true") != NULL,
              "an unquoted non-ASCII word is a word: %s", verdict);
        /* And its token span counts BYTES: 7 + six UTF-8 bytes. */
        CHECK(strstr(verdict,
                     "{\"start\":7,\"end\":13,\"kind\":\"word\",\"role\":\"value\"}") != NULL,
              "a multi-byte word's span is a byte span: %s", verdict);
        wz_dissect_string_free(verdict);

        /* A non-ASCII character that is NOT a word character (the euro sign).
         * It died by a DIFFERENT route than the one above: its lead byte 0xE2
         * reads as an accented 'a', which is alphanumeric, so the word scan
         * started on a character that is not a word character at all. A fix
         * that only rejected high bytes would have passed the case above and
         * still mis-lexed this one, which is why both are here. */
        verdict = NULL;
        rc = wz_dissect_selector_diagnose("key == \xe2\x82\xac", &verdict);
        CHECK(rc == WZ_DISSECT_OK, "a refusal is still a diagnosis, rc=%d", rc);
        CHECK(verdict != NULL, "OK came back with no verdict");
        CHECK(strstr(verdict, "\"ok\":false") != NULL,
              "the euro sign is not a word character: %s", verdict);
        wz_dissect_string_free(verdict);
    }

    printf("  C1bo: C consumer linked the cdylib and read the tree\n");
    return 0;
}
