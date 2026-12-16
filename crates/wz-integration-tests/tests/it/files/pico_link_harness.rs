// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the link legs of the pico C ABI share: the probe program, compiled from one source against
//! the real zenoh-pico and against wz's drop-in, the process that runs one build of it, and the
//! relays in the test process that put a fault on the link between two of its processes.
//!
//! The stream relay ([`StreamProxy`]) carries every connection a dialler makes to one listener;
//! it stops reading what the dialler sends, or cuts every connection it carries and keeps
//! accepting, so a session that dials again is carried again. One relay stands before one listener,
//! so a fault on it leaves a link that does not go through it untouched. The group relay
//! ([`GroupRelay`]) joins two multicast groups of the loopback interface and loses, delays and so
//! reorders the publisher's frames while it impairs.
//!
//! `pico_link_qos_on_wz_capi` holds the drop-in to zenoh's definitions of congestion control and
//! reliability with them; `pico_link_policy_effects` measures what the session policies that act
//! on a full, stalled or cut link change in a pico program's puts and deliveries.
//!
//! The relays inject the fault from the same code for every library, which is what makes a
//! difference between two libraries' runs a statement about the libraries: a transport the program
//! supplies (`zext_transport_*`) is a wz door zenoh-pico does not have, and a fault injected there
//! could not be given to the control at all.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, VecDeque};
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, SocketAddrV4, TcpListener, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use wz_integration_tests::common::{
    compile_pico_program, compile_pico_source, zenoh_pico_include_dirs, zenoh_pico_library_dir,
    ChildGuard, PicoHeaderArm,
};

/// The probe, one source for both libraries. `argv`: `pub|sub <mode> listen|connect <endpoint>
/// [<endpoint>...]`; a session that connects dials every endpoint named.
///
/// It answers one line per command on stdin, after printing `ready` once its entities are
/// declared. Six streams, each with its own key and its own sequence numbers (the first eight
/// payload bytes, little endian): `drop` and `block` (half a unicast batch, reliable, the two
/// congestion controls), `rel` (64 B, reliable, an advanced publisher with sample-miss detection,
/// read by an advanced subscriber with a miss listener), `be` (64 B, best effort), and `drop64`
/// and `block64` (64 B, reliable, the two congestion controls).
///
/// No sample is fragmented. A zenoh-pico receiver drops a fragmented message longer than its
/// reassembly buffer (`vendor/zenoh-pico/src/transport/unicast/rx.c` @
/// `if ((_z_wbuf_len(dbuf) + msg->_payload.len) > Z_FRAG_MAX_SIZE) {`), which the reference arm
/// sets to 4096 bytes over 2048-byte batches (`vendor/zenoh-pico/include/zenoh-pico/config.h.in`
/// @ `#define Z_FRAG_MAX_SIZE @FRAG_MAX_SIZE@`): an 8 KiB sample never reached the control's
/// subscriber at all, a limit of the receiver that a congestion run must not measure.
///
/// Publisher commands: `match <stream> <ms>`, `peer <ms>`, `put <stream> <count> <interval_us>`,
/// `fill <ms>` (a thread puts `block` samples until one stays in the call for 300 ms),
/// `drop <ms> <interval_us>` (`drop` samples for that long), `unfill <ms>` (stop the filler),
/// `run <stream> <ms> <interval_us>` (a thread of the stream's own puts one sample every interval
/// for that long, answered `running <stream> from=<first number>`; two streams run at once),
/// `inflight <stream>` (`inflight <stream> us=<how long its current put has been in the call>`, 0
/// between puts), `stop <stream>` (the run ends after the put it is in, answered `stopping`) and
/// `join <stream> <timeout_ms>` (waits for that thread and answers `run <stream> sent= ok= err=
/// codes=<code>:<count>,... p50_us= p90_us= p99_us= max_us= next= done=`, the waits of its puts),
/// and `retry <attempts> <delay_us>` (the puts of `drop` and `drop64` state that bounded retry from
/// then on, answered `retry attempts= delay_us=`; `retry unsupported` from a build compiled without
/// `ZEXT_FEATURE_PUBLISH_RETRY`, which the control's always is).
/// Subscriber commands: `peer <ms>`, `report` (per stream its `stream` line, then a `dup` line
/// of the samples received twice and a `lost` line of the numbers missing below the highest
/// received, then `first_after_mark`), `mark` (the next sample received is timed, answered
/// `mark us=<now>`). Both: `peers` (`peers n=<count>`, and in client mode `routers n=<count>`),
/// `stamp` (`stamp us=<now>`, the clock every probe of the host reads), `watch` (a transport events
/// listener counts the transports the session gains and loses from then on, answered `watch rc=0`),
/// `transports` (`transports arrived=<count> left=<count>` since `watch`; both answer `unsupported`
/// under a header without `Z_FEATURE_CONNECTIVITY`), `quit`.
const PROBE_SRC: &str = r##"
#define _GNU_SOURCE
#include <errno.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

#include "zenoh-pico.h"
/* A drop-in that carries publish-retry is measured by this source compiled with that capability's
   macro and wz's extension header; the control and every other build never are. */
#if defined(ZEXT_FEATURE_PUBLISH_RETRY) && ZEXT_FEATURE_PUBLISH_RETRY == 1
#include "zext.h"
#endif

#if !defined(Z_FEATURE_UNSTABLE_API) || Z_FEATURE_ADVANCED_PUBLICATION != 1 || \
    Z_FEATURE_ADVANCED_SUBSCRIPTION != 1 || Z_FEATURE_MATCHING != 1 || Z_FEATURE_MULTI_THREAD != 1
#error "the link probe needs the unstable API, the advanced plane, matching and the multi-threaded arm"
#endif

#define STREAMS 6
#define DROP_S 0
#define BLOCK_S 1
#define REL_S 2
#define BE_S 3
#define DROP64_S 4
#define BLOCK64_S 5
/* Half a unicast batch: a congestion sample is never fragmented, so what it measures is the link
   and not the receiver's reassembly limit. */
#define BIG_PAYLOAD (Z_BATCH_UNICAST_SIZE / 2)
#define SMALL_PAYLOAD 64
#if BIG_PAYLOAD < SMALL_PAYLOAD
#error "the unicast batch of this header arm is too small for the link probe"
#endif
/* A blocking put that has been in the call this long is waiting for the link. */
#define FULL_US 300000ULL
#define SLOW_US 100000ULL
/* What a put answers for a send that failed, as its held transmit lock fails a dropping one:
   `_Z_ERR_TRANSPORT_TX_FAILED` of zenoh-pico's `utils/result.h`, spelled by value so that both
   header arms read it alike. */
#define TX_FAILED (-100)

static const char *const STREAM_KEY[STREAMS] = {"qos/cc/drop", "qos/cc/block", "qos/rel",
                                                "qos/be",      "qos/cc/drop64", "qos/cc/block64"};
static const char *const STREAM_NAME[STREAMS] = {"drop", "block", "rel", "be", "drop64", "block64"};
static const size_t STREAM_PAYLOAD[STREAMS] = {BIG_PAYLOAD,   BIG_PAYLOAD,   SMALL_PAYLOAD,
                                               SMALL_PAYLOAD, SMALL_PAYLOAD, SMALL_PAYLOAD};
/* The sequence numbers a subscriber tells apart per stream; a higher one is counted as overflow. */
#define SEEN_CAP (1ULL << 20)
/* The missing ranges a report lists per stream before it counts the rest. */
#define LOST_RANGES 32
/* The puts of one run whose wait is kept, and the error codes it counts apart. */
#define RUN_CAP 200000
#define RUN_CODES 8

static z_owned_session_t session;
static const z_loaned_session_t *zs = NULL;

static unsigned long long now_us(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (unsigned long long)ts.tv_sec * 1000000ULL + (unsigned long long)ts.tv_nsec / 1000ULL;
}

static void sleep_us(unsigned long long us) {
    struct timespec nap = {(time_t)(us / 1000000ULL), (long)(us % 1000000ULL) * 1000L};
    while (nanosleep(&nap, &nap) != 0 && errno == EINTR) {
    }
}

static int stream_of(const char *name) {
    for (int i = 0; i < STREAMS; i++) {
        if (strcmp(name, STREAM_NAME[i]) == 0) {
            return i;
        }
    }
    return -1;
}

/* ---- the receiving side ---- */

typedef struct {
    unsigned long long received;
    long long first;
    long long last;
    unsigned long long disorder;
    unsigned long long gaps;
    long long last_gap_at;
} rx_t;

static pthread_mutex_t rx_lock = PTHREAD_MUTEX_INITIALIZER;
static rx_t rx[STREAMS];
static unsigned long long missed_total = 0;
static unsigned long long miss_events = 0;
/* Which numbers of each stream have been received, so a duplicate is told from a reordering. */
static uint8_t seen[STREAMS][SEEN_CAP / 8];
static long long seen_high[STREAMS];
static unsigned long long duplicates[STREAMS];
static unsigned long long overflow[STREAMS];
/* The clock of the first sample after the last `mark`, 0 for none yet. */
static int mark_armed = 0;
static unsigned long long first_after_mark_us = 0;

static void record(int stream, long long seq) {
    pthread_mutex_lock(&rx_lock);
    if (mark_armed && first_after_mark_us == 0) {
        first_after_mark_us = now_us();
    }
    if (seq >= 0 && (unsigned long long)seq < SEEN_CAP) {
        uint8_t bit = (uint8_t)(1U << (seq & 7));
        uint8_t *byte = &seen[stream][seq >> 3];
        if (*byte & bit) {
            duplicates[stream]++;
        } else {
            *byte |= bit;
        }
        if (seq > seen_high[stream]) {
            seen_high[stream] = seq;
        }
    } else {
        overflow[stream]++;
    }
    rx_t *r = &rx[stream];
    r->received++;
    if (r->first < 0) {
        r->first = seq;
    }
    if (r->last >= 0 && seq <= r->last) {
        r->disorder++;
    } else {
        if (r->last >= 0 && seq > r->last + 1) {
            r->gaps++;
            r->last_gap_at = seq;
        }
        r->last = seq;
    }
    pthread_mutex_unlock(&rx_lock);
}

static void on_sample(z_loaned_sample_t *sample, void *context) {
    int stream = (int)(intptr_t)context;
    z_owned_slice_t slice;
    if (z_bytes_to_slice(z_sample_payload(sample), &slice) != Z_OK) {
        return;
    }
    const z_loaned_slice_t *view = z_slice_loan(&slice);
    const uint8_t *data = z_slice_data(view);
    if (data != NULL && z_slice_len(view) >= 8) {
        unsigned long long seq = 0;
        for (int i = 0; i < 8; i++) {
            seq |= (unsigned long long)data[i] << (8 * i);
        }
        record(stream, (long long)seq);
    }
    z_slice_drop(z_slice_move(&slice));
}

static void on_miss(const ze_miss_t *miss, void *context) {
    (void)context;
    pthread_mutex_lock(&rx_lock);
    missed_total += miss->nb;
    miss_events++;
    pthread_mutex_unlock(&rx_lock);
}

static z_owned_subscriber_t subs[STREAMS];
static int sub_declared[STREAMS];
static ze_owned_advanced_subscriber_t rel_sub;
static int rel_sub_declared = 0;

/* Which declaration failed, and what it answered, for the line that reports the failure. */
static const char *declare_failed_step = "none";
static int declare_failed_stream = -1;
static int declare_failed_rc = 0;

static int declare_failure(int stream, const char *step, z_result_t rc) {
    declare_failed_stream = stream;
    declare_failed_step = step;
    declare_failed_rc = (int)rc;
    return -1;
}

static int declare_subscribers(void) {
    for (int i = 0; i < STREAMS; i++) {
        z_view_keyexpr_t ke;
        z_result_t rc = z_view_keyexpr_from_str(&ke, STREAM_KEY[i]);
        if (rc != Z_OK) {
            return declare_failure(i, "keyexpr", rc);
        }
        z_owned_closure_sample_t closure;
        z_closure_sample(&closure, on_sample, NULL, (void *)(intptr_t)i);
        if (i == REL_S) {
            ze_advanced_subscriber_options_t opts;
            ze_advanced_subscriber_options_default(&opts);
            rc = ze_declare_advanced_subscriber(zs, &rel_sub, z_view_keyexpr_loan(&ke), z_closure_sample_move(&closure),
                                                &opts);
            if (rc != Z_OK) {
                return declare_failure(i, "advanced-subscriber", rc);
            }
            rel_sub_declared = 1;
            ze_owned_closure_miss_t miss;
            ze_closure_miss(&miss, on_miss, NULL, NULL);
            rc = ze_advanced_subscriber_declare_background_sample_miss_listener(ze_advanced_subscriber_loan(&rel_sub),
                                                                                ze_closure_miss_move(&miss));
            if (rc != Z_OK) {
                return declare_failure(i, "miss-listener", rc);
            }
        } else {
            rc = z_declare_subscriber(zs, &subs[i], z_view_keyexpr_loan(&ke), z_closure_sample_move(&closure), NULL);
            if (rc != Z_OK) {
                return declare_failure(i, "subscriber", rc);
            }
            sub_declared[i] = 1;
        }
    }
    return 0;
}

typedef struct {
    unsigned long long count;
    unsigned long long duplicates;
    unsigned long long overflow;
    int ranges;
    unsigned long long more;
    unsigned long long lo[LOST_RANGES];
    unsigned long long hi[LOST_RANGES];
} lost_t;

/* The numbers of `stream` missing from 0 to the highest received, as ranges; under rx_lock. */
static void lost_of(int stream, lost_t *out) {
    memset(out, 0, sizeof *out);
    out->duplicates = duplicates[stream];
    out->overflow = overflow[stream];
    long long high = seen_high[stream];
    long long from = -1;
    for (long long seq = 0; seq <= high + 1; seq++) {
        int missing = seq <= high && !(seen[stream][seq >> 3] & (1U << (seq & 7)));
        if (missing) {
            out->count++;
            if (from < 0) {
                from = seq;
            }
        } else if (from >= 0) {
            if (out->ranges < LOST_RANGES) {
                out->lo[out->ranges] = (unsigned long long)from;
                out->hi[out->ranges] = (unsigned long long)(seq - 1);
                out->ranges++;
            } else {
                out->more++;
            }
            from = -1;
        }
    }
}

static void report(void) {
    rx_t copy[STREAMS];
    static lost_t lost[STREAMS];
    pthread_mutex_lock(&rx_lock);
    memcpy(copy, rx, sizeof copy);
    unsigned long long missed = missed_total;
    unsigned long long events = miss_events;
    for (int i = 0; i < STREAMS; i++) {
        lost_of(i, &lost[i]);
    }
    unsigned long long marked = first_after_mark_us;
    pthread_mutex_unlock(&rx_lock);
    for (int i = 0; i < STREAMS; i++) {
        printf("stream %s received=%llu first=%lld last=%lld disorder=%llu gaps=%llu last_gap_at=%lld\n", STREAM_NAME[i],
               copy[i].received, copy[i].first, copy[i].last, copy[i].disorder, copy[i].gaps, copy[i].last_gap_at);
    }
    printf("missed total=%llu events=%llu\n", missed, events);
    for (int i = 0; i < STREAMS; i++) {
        printf("dup %s duplicates=%llu\n", STREAM_NAME[i], lost[i].duplicates);
        printf("lost %s count=%llu overflow=%llu ranges=", STREAM_NAME[i], lost[i].count, lost[i].overflow);
        if (lost[i].ranges == 0) {
            printf("none");
        }
        for (int k = 0; k < lost[i].ranges; k++) {
            printf("%s%llu-%llu", k == 0 ? "" : ",", lost[i].lo[k], lost[i].hi[k]);
        }
        if (lost[i].more > 0) {
            printf(" +%llu more", lost[i].more);
        }
        printf("\n");
    }
    printf("first_after_mark us=%llu\n", marked);
    printf("end\n");
}

static void mark(void) {
    pthread_mutex_lock(&rx_lock);
    mark_armed = 1;
    first_after_mark_us = 0;
    unsigned long long at = now_us();
    pthread_mutex_unlock(&rx_lock);
    printf("mark us=%llu\n", at);
}

/* ---- the sending side ---- */

static z_owned_publisher_t pubs[STREAMS];
static int pub_declared[STREAMS];
static ze_owned_advanced_publisher_t rel_pub;
static int rel_pub_declared = 0;
static unsigned long long next_seq[STREAMS];
#if defined(ZEXT_FEATURE_PUBLISH_RETRY) && ZEXT_FEATURE_PUBLISH_RETRY == 1
/* The bounded retry the puts of the two drop streams state (`retry`), all zero for none. Set before
   a run starts, so the run's thread reads it after its creation. */
static uint32_t retry_attempts = 0;
static uint32_t retry_delay_us = 0;
#endif

static int declare_publishers(void) {
    for (int i = 0; i < STREAMS; i++) {
        z_view_keyexpr_t ke;
        if (z_view_keyexpr_from_str(&ke, STREAM_KEY[i]) != Z_OK) {
            return -1;
        }
        if (i == REL_S) {
            ze_advanced_publisher_options_t opts;
            ze_advanced_publisher_options_default(&opts);
            opts.publisher_options.congestion_control = Z_CONGESTION_CONTROL_DROP;
            opts.publisher_options.reliability = Z_RELIABILITY_RELIABLE;
            ze_advanced_publisher_sample_miss_detection_options_default(&opts.sample_miss_detection);
            opts.sample_miss_detection.is_enabled = true;
            if (ze_declare_advanced_publisher(zs, &rel_pub, z_view_keyexpr_loan(&ke), &opts) != Z_OK) {
                return -1;
            }
            rel_pub_declared = 1;
        } else {
            z_publisher_options_t opts;
            z_publisher_options_default(&opts);
            opts.congestion_control =
                (i == BLOCK_S || i == BLOCK64_S) ? Z_CONGESTION_CONTROL_BLOCK : Z_CONGESTION_CONTROL_DROP;
            opts.reliability = i == BE_S ? Z_RELIABILITY_BEST_EFFORT : Z_RELIABILITY_RELIABLE;
            if (z_declare_publisher(zs, &pubs[i], z_view_keyexpr_loan(&ke), &opts) != Z_OK) {
                return -1;
            }
            pub_declared[i] = 1;
        }
    }
    return 0;
}

static z_result_t put_one(int stream, unsigned long long seq) {
    uint8_t buf[BIG_PAYLOAD];
    size_t len = STREAM_PAYLOAD[stream];
    memset(buf, 0x5a, len);
    for (int i = 0; i < 8; i++) {
        buf[i] = (uint8_t)(seq >> (8 * i));
    }
    z_owned_bytes_t payload;
    z_result_t rc = z_bytes_copy_from_buf(&payload, buf, len);
    if (rc != Z_OK) {
        return rc;
    }
    if (stream == REL_S) {
        return ze_advanced_publisher_put(ze_advanced_publisher_loan(&rel_pub), z_bytes_move(&payload), NULL);
    }
#if defined(ZEXT_FEATURE_PUBLISH_RETRY) && ZEXT_FEATURE_PUBLISH_RETRY == 1
    if (retry_attempts > 0 && (stream == DROP_S || stream == DROP64_S)) {
        zext_publisher_put_options_t ext = {.struct_size = sizeof ext};
        zext_publisher_put_options_default(&ext);
        ext.retry.attempts = retry_attempts;
        ext.retry.delay_us = retry_delay_us;
        return zext_publisher_put(z_publisher_loan(&pubs[stream]), z_bytes_move(&payload), NULL, &ext);
    }
#endif
    return z_publisher_put(z_publisher_loan(&pubs[stream]), z_bytes_move(&payload), NULL);
}

/* `retry <attempts> <delay_us>`: the drop streams' puts state that retry from now on. */
static void set_retry(unsigned long long attempts, unsigned long long delay_us) {
#if defined(ZEXT_FEATURE_PUBLISH_RETRY) && ZEXT_FEATURE_PUBLISH_RETRY == 1
    if (attempts == 0 || attempts > UINT32_MAX || delay_us > UINT32_MAX) {
        printf("error retry attempts=%llu delay_us=%llu out of range\n", attempts, delay_us);
        return;
    }
    retry_attempts = (uint32_t)attempts;
    retry_delay_us = (uint32_t)delay_us;
    printf("retry attempts=%u delay_us=%u\n", (unsigned)retry_attempts, (unsigned)retry_delay_us);
#else
    (void)attempts;
    (void)delay_us;
    printf("retry unsupported\n");
#endif
}

static void count_peer(const z_id_t *id, void *context) {
    (void)id;
    (*(int *)context)++;
}

static int wait_peer(unsigned long long timeout_ms) {
    unsigned long long deadline = now_us() + timeout_ms * 1000ULL;
    do {
        int peers = 0;
        z_owned_closure_zid_t closure;
        z_closure_zid(&closure, count_peer, NULL, &peers);
        z_info_peers_zid(zs, z_closure_zid_move(&closure));
        if (peers > 0) {
            return 1;
        }
        sleep_us(10000);
    } while (now_us() < deadline);
    return 0;
}

static int matched_now(int stream) {
    z_matching_status_t status;
    if (stream == REL_S) {
        return rel_pub_declared &&
               ze_advanced_publisher_get_matching_status(ze_advanced_publisher_loan(&rel_pub), &status) == Z_OK &&
               status.matching;
    }
    return pub_declared[stream] && z_publisher_get_matching_status(z_publisher_loan(&pubs[stream]), &status) == Z_OK &&
           status.matching;
}

static int wait_match(int stream, unsigned long long timeout_ms) {
    if (stream < 0) {
        return 0;
    }
    unsigned long long deadline = now_us() + timeout_ms * 1000ULL;
    do {
        if (matched_now(stream)) {
            return 1;
        }
        sleep_us(10000);
    } while (now_us() < deadline);
    return 0;
}

static void put_many(int stream, unsigned long long count, unsigned long long interval_us) {
    unsigned long long ok = 0, err = 0, max = 0;
    for (unsigned long long i = 0; i < count; i++) {
        unsigned long long start = now_us();
        z_result_t rc = put_one(stream, next_seq[stream]++);
        unsigned long long took = now_us() - start;
        if (rc == Z_OK) {
            ok++;
        } else {
            err++;
        }
        if (took > max) {
            max = took;
        }
        if (interval_us > 0 && i + 1 < count) {
            sleep_us(interval_us);
        }
    }
    printf("put %s sent=%llu ok=%llu err=%llu max_us=%llu next=%llu\n", STREAM_NAME[stream], count, ok, err, max,
           next_seq[stream]);
}

/* The filler: blocking puts on `block`, one after another, until told to stop. */
static atomic_int filler_stop;
static atomic_int filler_running;
static atomic_int filler_done;
static atomic_ullong filler_since;
static atomic_ullong filler_started;
static atomic_ullong filler_ok;
static atomic_ullong filler_err;
static atomic_ullong filler_max;
static pthread_t filler;

static void *filler_main(void *arg) {
    (void)arg;
    while (!atomic_load(&filler_stop)) {
        unsigned long long seq = next_seq[BLOCK_S]++;
        unsigned long long start = now_us();
        atomic_store(&filler_since, start);
        atomic_fetch_add(&filler_started, 1ULL);
        z_result_t rc = put_one(BLOCK_S, seq);
        unsigned long long took = now_us() - start;
        atomic_store(&filler_since, 0ULL);
        if (rc == Z_OK) {
            atomic_fetch_add(&filler_ok, 1ULL);
        } else {
            atomic_fetch_add(&filler_err, 1ULL);
            sleep_us(200);
        }
        if (took > atomic_load(&filler_max)) {
            atomic_store(&filler_max, took);
        }
    }
    atomic_store(&filler_done, 1);
    return NULL;
}

static void fill(unsigned long long timeout_ms) {
    if (atomic_load(&filler_running) || !pub_declared[BLOCK_S]) {
        printf("error fill cannot start\n");
        return;
    }
    atomic_store(&filler_stop, 0);
    atomic_store(&filler_done, 0);
    atomic_store(&filler_since, 0ULL);
    atomic_store(&filler_started, 0ULL);
    atomic_store(&filler_ok, 0ULL);
    atomic_store(&filler_err, 0ULL);
    atomic_store(&filler_max, 0ULL);
    if (pthread_create(&filler, NULL, filler_main, NULL) != 0) {
        printf("error fill thread\n");
        return;
    }
    atomic_store(&filler_running, 1);
    unsigned long long start = now_us();
    unsigned long long deadline = start + timeout_ms * 1000ULL;
    int full = 0;
    for (;;) {
        unsigned long long since = atomic_load(&filler_since);
        unsigned long long now = now_us();
        if (since != 0 && now > since && now - since >= FULL_US) {
            full = 1;
            break;
        }
        if (now >= deadline) {
            break;
        }
        sleep_us(1000);
    }
    printf("fill full=%d after_ms=%llu started=%llu ok=%llu err=%llu\n", full, (now_us() - start) / 1000ULL,
           (unsigned long long)atomic_load(&filler_started), (unsigned long long)atomic_load(&filler_ok),
           (unsigned long long)atomic_load(&filler_err));
}

static void drop_for(unsigned long long duration_ms, unsigned long long interval_us) {
    unsigned long long sent = 0, ok = 0, err = 0, tx_failed = 0, max = 0, slow = 0;
    /* The first and the last answer that is neither Z_OK nor TX_FAILED, 0 for none. */
    int other_first = 0, other_last = 0;
    unsigned long long deadline = now_us() + duration_ms * 1000ULL;
    while (now_us() < deadline) {
        unsigned long long start = now_us();
        z_result_t rc = put_one(DROP_S, next_seq[DROP_S]++);
        unsigned long long took = now_us() - start;
        sent++;
        if (rc == Z_OK) {
            ok++;
        } else {
            err++;
            if (rc == TX_FAILED) {
                tx_failed++;
            } else {
                if (other_first == 0) {
                    other_first = (int)rc;
                }
                other_last = (int)rc;
            }
        }
        if (took > max) {
            max = took;
        }
        if (took > SLOW_US) {
            slow++;
        }
        if (interval_us > 0) {
            sleep_us(interval_us);
        }
    }
    printf("drop sent=%llu ok=%llu err=%llu tx_failed=%llu other_first=%d other_last=%d max_us=%llu slow=%llu "
           "next=%llu\n",
           sent, ok, err, tx_failed, other_first, other_last, max, slow, next_seq[DROP_S]);
}

static void unfill(unsigned long long timeout_ms) {
    if (!atomic_load(&filler_running)) {
        printf("error unfill idle\n");
        return;
    }
    atomic_store(&filler_stop, 1);
    unsigned long long deadline = now_us() + timeout_ms * 1000ULL;
    while (!atomic_load(&filler_done) && now_us() < deadline) {
        sleep_us(1000);
    }
    int done = atomic_load(&filler_done);
    if (done) {
        pthread_join(filler, NULL);
        atomic_store(&filler_running, 0);
    }
    printf("unfill done=%d started=%llu ok=%llu err=%llu max_us=%llu next=%llu\n", done,
           (unsigned long long)atomic_load(&filler_started), (unsigned long long)atomic_load(&filler_ok),
           (unsigned long long)atomic_load(&filler_err), (unsigned long long)atomic_load(&filler_max),
           done ? next_seq[BLOCK_S] : 0ULL);
}

/* ---- runs: one thread per stream that puts at a pace and keeps the wait of every put ---- */

typedef struct {
    pthread_t thread;
    /* A thread was started and has not been joined. */
    atomic_int running;
    atomic_int done;
    unsigned long long duration_ms;
    unsigned long long interval_us;
    unsigned long long from;
    atomic_ullong sent;
    atomic_ullong ok;
    atomic_ullong max;
    /* When the put the thread is in now began, 0 between puts: how long the link has held it. */
    atomic_ullong put_since;
    /* Asked to end before its length is over. */
    atomic_int stop;
    /* Written by the run's thread before `sent` counts the put, so a reader of `sent` reads them. */
    uint32_t took[RUN_CAP];
    int code[RUN_CODES];
    unsigned long long code_count[RUN_CODES];
    int codes;
    unsigned long long code_other;
} run_t;

static run_t runs[STREAMS];
static pthread_mutex_t runs_lock = PTHREAD_MUTEX_INITIALIZER;

static int run_active(int stream) { return stream >= 0 && atomic_load(&runs[stream].running); }

static void count_code(run_t *r, int rc) {
    pthread_mutex_lock(&runs_lock);
    int k = 0;
    while (k < r->codes && r->code[k] != rc) {
        k++;
    }
    if (k < r->codes) {
        r->code_count[k]++;
    } else if (r->codes < RUN_CODES) {
        r->code[r->codes] = rc;
        r->code_count[r->codes] = 1;
        r->codes++;
    } else {
        r->code_other++;
    }
    pthread_mutex_unlock(&runs_lock);
}

static void *run_main(void *arg) {
    int stream = (int)(intptr_t)arg;
    run_t *r = &runs[stream];
    unsigned long long start = now_us();
    unsigned long long end = start + r->duration_ms * 1000ULL;
    unsigned long long due = start;
    while (now_us() < end && !atomic_load(&r->stop)) {
        unsigned long long before = now_us();
        atomic_store(&r->put_since, before);
        z_result_t rc = put_one(stream, next_seq[stream]++);
        unsigned long long took = now_us() - before;
        atomic_store(&r->put_since, 0ULL);
        unsigned long long i = atomic_load(&r->sent);
        if (i < RUN_CAP) {
            r->took[i] = took > UINT32_MAX ? UINT32_MAX : (uint32_t)took;
        }
        if (rc == Z_OK) {
            atomic_fetch_add(&r->ok, 1ULL);
        } else {
            count_code(r, (int)rc);
        }
        if (took > atomic_load(&r->max)) {
            atomic_store(&r->max, took);
        }
        atomic_store(&r->sent, i + 1);
        /* A put that waited past its slot is not made up for: the pace stays one put an interval. */
        due += r->interval_us;
        unsigned long long now = now_us();
        if (due > now) {
            sleep_us(due - now);
        } else {
            due = now;
        }
    }
    atomic_store(&r->done, 1);
    return NULL;
}

static void run_start(int stream, unsigned long long duration_ms, unsigned long long interval_us) {
    int declared = stream == REL_S ? rel_pub_declared : pub_declared[stream];
    if (!declared || run_active(stream) || (stream == BLOCK_S && atomic_load(&filler_running))) {
        printf("error run %s cannot start\n", STREAM_NAME[stream]);
        return;
    }
    run_t *r = &runs[stream];
    atomic_store(&r->done, 0);
    atomic_store(&r->sent, 0ULL);
    atomic_store(&r->ok, 0ULL);
    atomic_store(&r->max, 0ULL);
    atomic_store(&r->put_since, 0ULL);
    atomic_store(&r->stop, 0);
    pthread_mutex_lock(&runs_lock);
    r->codes = 0;
    r->code_other = 0;
    pthread_mutex_unlock(&runs_lock);
    r->duration_ms = duration_ms;
    r->interval_us = interval_us;
    r->from = next_seq[stream];
    if (pthread_create(&r->thread, NULL, run_main, (void *)(intptr_t)stream) != 0) {
        printf("error run %s thread\n", STREAM_NAME[stream]);
        return;
    }
    atomic_store(&r->running, 1);
    printf("running %s from=%llu\n", STREAM_NAME[stream], r->from);
}

/* How long the put the run of `stream` is in now has been in the call, 0 between puts. */
static void run_inflight(int stream) {
    unsigned long long since = atomic_load(&runs[stream].put_since);
    unsigned long long now = now_us();
    printf("inflight %s us=%llu\n", STREAM_NAME[stream], since != 0 && now > since ? now - since : 0ULL);
}

/* Ask the run of `stream` to end after the put it is in; `join` waits for it. */
static void run_stop(int stream) {
    if (!atomic_load(&runs[stream].running)) {
        printf("error stop %s idle\n", STREAM_NAME[stream]);
        return;
    }
    atomic_store(&runs[stream].stop, 1);
    printf("stopping %s\n", STREAM_NAME[stream]);
}

static int cmp_u32(const void *a, const void *b) {
    uint32_t x = *(const uint32_t *)a;
    uint32_t y = *(const uint32_t *)b;
    return (x > y) - (x < y);
}

/* The nearest-rank percentile `p` of the `n` sorted waits. */
static unsigned long long percentile(const uint32_t *sorted, unsigned long long n, unsigned long long p) {
    if (n == 0) {
        return 0;
    }
    unsigned long long rank = (p * n + 99ULL) / 100ULL;
    return sorted[rank == 0 ? 0 : rank - 1];
}

static void run_join(int stream, unsigned long long timeout_ms) {
    run_t *r = &runs[stream];
    if (!atomic_load(&r->running)) {
        printf("error join %s idle\n", STREAM_NAME[stream]);
        return;
    }
    unsigned long long deadline = now_us() + timeout_ms * 1000ULL;
    while (!atomic_load(&r->done) && now_us() < deadline) {
        sleep_us(1000);
    }
    int done = atomic_load(&r->done);
    if (done) {
        pthread_join(r->thread, NULL);
        atomic_store(&r->running, 0);
    }
    unsigned long long sent = atomic_load(&r->sent);
    unsigned long long ok = atomic_load(&r->ok);
    unsigned long long kept = sent < RUN_CAP ? sent : RUN_CAP;
    uint32_t *sorted = malloc((size_t)(kept > 0 ? kept : 1) * sizeof *sorted);
    if (sorted == NULL) {
        printf("error join %s memory\n", STREAM_NAME[stream]);
        return;
    }
    memcpy(sorted, r->took, (size_t)kept * sizeof *sorted);
    qsort(sorted, (size_t)kept, sizeof *sorted, cmp_u32);
    char codes[256];
    size_t used = 0;
    codes[0] = '\0';
    pthread_mutex_lock(&runs_lock);
    for (int k = 0; k < r->codes && used < sizeof codes; k++) {
        int w = snprintf(codes + used, sizeof codes - used, "%s%d:%llu", k == 0 ? "" : ",", r->code[k],
                         r->code_count[k]);
        used += w > 0 ? (size_t)w : 0;
    }
    if (r->code_other > 0 && used < sizeof codes) {
        snprintf(codes + used, sizeof codes - used, "%sother:%llu", used == 0 ? "" : ",", r->code_other);
    }
    pthread_mutex_unlock(&runs_lock);
    printf("run %s sent=%llu ok=%llu err=%llu codes=%s p50_us=%llu p90_us=%llu p99_us=%llu max_us=%llu next=%llu "
           "done=%d\n",
           STREAM_NAME[stream], sent, ok, sent - ok, codes[0] == '\0' ? "none" : codes, percentile(sorted, kept, 50),
           percentile(sorted, kept, 90), percentile(sorted, kept, 99), (unsigned long long)atomic_load(&r->max),
           r->from + sent, done);
    free(sorted);
}

/* ---- what both sides answer about themselves ---- */

static int is_client = 0;

/* ---- the session's transports ---- */

#if Z_FEATURE_CONNECTIVITY == 1
/* The transports the session gained and lost since `watch`: for a member of a group, each member
   it admitted and each it let go of. */
static atomic_ullong transports_arrived;
static atomic_ullong transports_left;
static z_owned_transport_events_listener_t transport_watch;
static int transport_watching = 0;

static void on_transport_event(z_loaned_transport_event_t *event, void *context) {
    (void)context;
    if (z_transport_event_kind(event) == Z_SAMPLE_KIND_PUT) {
        atomic_fetch_add(&transports_arrived, 1);
    } else {
        atomic_fetch_add(&transports_left, 1);
    }
}
#endif

static void watch(void) {
#if Z_FEATURE_CONNECTIVITY == 1
    if (!transport_watching) {
        z_owned_closure_transport_event_t closure;
        z_closure_transport_event(&closure, on_transport_event, NULL, NULL);
        z_result_t rc =
            z_declare_transport_events_listener(zs, &transport_watch, z_closure_transport_event_move(&closure), NULL);
        if (rc != Z_OK) {
            printf("watch rc=%d\n", (int)rc);
            return;
        }
        transport_watching = 1;
    }
    printf("watch rc=0\n");
#else
    printf("watch unsupported\n");
#endif
}

static void transports(void) {
#if Z_FEATURE_CONNECTIVITY == 1
    printf("transports arrived=%llu left=%llu\n", (unsigned long long)atomic_load(&transports_arrived),
           (unsigned long long)atomic_load(&transports_left));
#else
    printf("transports unsupported\n");
#endif
}

static void peers(void) {
    int count = 0;
    z_owned_closure_zid_t closure;
    z_closure_zid(&closure, count_peer, NULL, &count);
    z_info_peers_zid(zs, z_closure_zid_move(&closure));
    printf("peers n=%d\n", count);
    if (is_client) {
        int routers = 0;
        z_owned_closure_zid_t each;
        z_closure_zid(&each, count_peer, NULL, &routers);
        z_info_routers_zid(zs, z_closure_zid_move(&each));
        printf("routers n=%d\n", routers);
    }
}

/* ---- the command loop ---- */

static void serve(int is_pub) {
    char line[256];
    printf("ready\n");
    while (fgets(line, sizeof line, stdin) != NULL) {
        char cmd[32] = {0};
        char word[32] = {0};
        unsigned long long a = 0, b = 0;
        int n = sscanf(line, "%31s %31s %llu %llu", cmd, word, &a, &b);
        if (n < 1) {
            continue;
        }
        unsigned long long first = n >= 2 ? strtoull(word, NULL, 10) : 0ULL;
        if (strcmp(cmd, "quit") == 0) {
            return;
        } else if (strcmp(cmd, "peer") == 0 && n >= 2) {
            printf("peer %d\n", wait_peer(first));
        } else if (!is_pub && strcmp(cmd, "report") == 0) {
            report();
        } else if (!is_pub && strcmp(cmd, "mark") == 0) {
            mark();
        } else if (strcmp(cmd, "peers") == 0) {
            peers();
        } else if (strcmp(cmd, "stamp") == 0) {
            printf("stamp us=%llu\n", now_us());
        } else if (strcmp(cmd, "watch") == 0) {
            watch();
        } else if (strcmp(cmd, "transports") == 0) {
            transports();
        } else if (is_pub && strcmp(cmd, "retry") == 0 && n >= 3) {
            set_retry(first, a);
        } else if (is_pub && strcmp(cmd, "run") == 0 && n >= 4 && stream_of(word) >= 0) {
            run_start(stream_of(word), a, b);
        } else if (is_pub && strcmp(cmd, "join") == 0 && n >= 3 && stream_of(word) >= 0) {
            run_join(stream_of(word), a);
        } else if (is_pub && strcmp(cmd, "inflight") == 0 && n >= 2 && stream_of(word) >= 0) {
            run_inflight(stream_of(word));
        } else if (is_pub && strcmp(cmd, "stop") == 0 && n >= 2 && stream_of(word) >= 0) {
            run_stop(stream_of(word));
        } else if (is_pub && strcmp(cmd, "match") == 0 && n >= 3) {
            printf("match %s %d\n", word, wait_match(stream_of(word), a));
        } else if (is_pub && strcmp(cmd, "put") == 0 && n >= 4 && stream_of(word) >= 0) {
            int stream = stream_of(word);
            if (stream == BLOCK_S && atomic_load(&filler_running)) {
                printf("error put block while the filler runs\n");
            } else if (run_active(stream)) {
                printf("error put %s while it runs\n", word);
            } else {
                put_many(stream, a, b);
            }
        } else if (is_pub && strcmp(cmd, "fill") == 0 && n >= 2 && run_active(BLOCK_S)) {
            printf("error fill while block runs\n");
        } else if (is_pub && strcmp(cmd, "fill") == 0 && n >= 2) {
            fill(first);
        } else if (is_pub && strcmp(cmd, "drop") == 0 && n >= 3 && run_active(DROP_S)) {
            printf("error drop while it runs\n");
        } else if (is_pub && strcmp(cmd, "drop") == 0 && n >= 3) {
            drop_for(first, a);
        } else if (is_pub && strcmp(cmd, "unfill") == 0 && n >= 2) {
            unfill(first);
        } else {
            printf("error unknown %s\n", cmd);
        }
    }
}

int main(int argc, char **argv) {
    setvbuf(stdout, NULL, _IOLBF, 0);
    int listens = argc >= 4 && strcmp(argv[3], "listen") == 0;
    if (argc < 5 || (listens && argc != 5) || (strcmp(argv[1], "pub") != 0 && strcmp(argv[1], "sub") != 0)) {
        fprintf(stderr, "usage: %s pub|sub <mode> listen <endpoint> | connect <endpoint> [<endpoint>...]\n",
                argv[0]);
        return 2;
    }
    int is_pub = strcmp(argv[1], "pub") == 0;
    is_client = strcmp(argv[2], "client") == 0;
    for (int i = 0; i < STREAMS; i++) {
        rx[i].first = -1;
        rx[i].last = -1;
        rx[i].last_gap_at = -1;
        seen_high[i] = -1;
    }
    z_owned_config_t config;
    z_config_default(&config);
    zp_config_insert(z_config_loan_mut(&config), Z_CONFIG_MODE_KEY, argv[2]);
    for (int i = 4; i < argc; i++) {
        zp_config_insert(z_config_loan_mut(&config), listens ? Z_CONFIG_LISTEN_KEY : Z_CONFIG_CONNECT_KEY, argv[i]);
    }
    z_result_t opened = z_open(&session, z_config_move(&config), NULL);
    if (opened != Z_OK) {
        printf("error open %d\n", (int)opened);
        return 1;
    }
    zs = z_session_loan(&session);
    if ((is_pub ? declare_publishers() : declare_subscribers()) != 0) {
        printf("error declare stream=%s step=%s rc=%d\n",
               declare_failed_stream < 0 ? "none" : STREAM_NAME[declare_failed_stream], declare_failed_step,
               declare_failed_rc);
        fflush(stdout);
        _exit(1);
    }
    serve(is_pub);
    if (atomic_load(&filler_running) && !atomic_load(&filler_done)) {
        /* A put still inside the library: nothing it uses may be dropped under it. */
        printf("bye unclean\n");
        fflush(stdout);
        _exit(3);
    }
    if (atomic_load(&filler_running)) {
        pthread_join(filler, NULL);
    }
    for (int i = 0; i < STREAMS; i++) {
        if (atomic_load(&runs[i].running) && !atomic_load(&runs[i].done)) {
            printf("bye unclean\n");
            fflush(stdout);
            _exit(3);
        }
        if (atomic_load(&runs[i].running)) {
            pthread_join(runs[i].thread, NULL);
        }
    }
    for (int i = 0; i < STREAMS; i++) {
        if (pub_declared[i]) {
            z_publisher_drop(z_publisher_move(&pubs[i]));
        }
        if (sub_declared[i]) {
            z_subscriber_drop(z_subscriber_move(&subs[i]));
        }
    }
    if (rel_pub_declared) {
        ze_advanced_publisher_drop(ze_advanced_publisher_move(&rel_pub));
    }
    if (rel_sub_declared) {
        ze_advanced_subscriber_drop(ze_advanced_subscriber_move(&rel_sub));
    }
#if Z_FEATURE_CONNECTIVITY == 1
    if (transport_watching) {
        z_undeclare_transport_events_listener(z_transport_events_listener_move(&transport_watch));
    }
#endif
    z_close(z_session_loan_mut(&session), NULL);
    z_session_drop(z_session_move(&session));
    printf("bye\n");
    return 0;
}
"##;

/// How many lines of a probe's stderr a failure quotes.
const STDERR_TAIL: usize = 60;
/// The two builds of the probe, and the directory that holds them.
pub(super) struct Probes {
    _dir: tempfile::TempDir,
    pub(super) pico: PathBuf,
    pub(super) wz: PathBuf,
}

impl Probes {
    /// Compile the probe against the real zenoh-pico and against wz's drop-in, through the same
    /// header arm. A probe that does not build is a hard failure, never a skip.
    pub(super) fn build() -> Self {
        Self::build_linking(|| PicoHeaderArm::MultiThreaded.wz_cdylib(), false)
    }

    /// [`Probes::build`], with the drop-in linked from `cdylib` (a `libwz_capi_pico.so` built
    /// for the reference header arm) instead of the one the header arm resolves. With
    /// `publish_retry` that library carries `publish-retry`, and its probe is compiled with wz's
    /// extension header and the capability's macro, so its drop streams can state a retry.
    pub(super) fn build_with(cdylib: &Path, publish_retry: bool) -> Self {
        assert!(
            cdylib.is_file(),
            "{} is not a file: the drop-in to measure is not built",
            cdylib.display()
        );
        Self::build_linking(|| cdylib.to_path_buf(), publish_retry)
    }

    /// The control's build first, then the drop-in `cdylib` names.
    fn build_linking(cdylib: impl FnOnce() -> PathBuf, publish_retry: bool) -> Self {
        let ControlProbe { _dir: dir, pico } = ControlProbe::build();
        let src = dir.path().join(PROBE_FILE);
        let arm = PicoHeaderArm::MultiThreaded;
        let cdylib = cdylib();
        let mut includes = arm.include_dirs().to_vec();
        let mut defines = Vec::new();
        if publish_retry {
            includes.push(wz_codegen_build::data_dir("crates/wz-capi-core/include"));
            defines.push("ZEXT_FEATURE_PUBLISH_RETRY=1");
        }
        let wz = compile_pico_program(
            &src,
            &[],
            &defines,
            dir.path(),
            &includes,
            cdylib.parent().expect("the cdylib has a directory"),
            "wz_capi_pico",
        )
        .unwrap_or_else(|diag| panic!("the probe does not build against wz's drop-in\n{diag}"));
        Self {
            _dir: dir,
            pico,
            wz,
        }
    }
}

/// The probe's source file, in the directory of its builds.
const PROBE_FILE: &str = "link_qos_probe.c";

/// The probe built against the real zenoh-pico alone, and the directory that holds it: what a
/// measurement of the control needs when no drop-in is given.
pub(super) struct ControlProbe {
    _dir: tempfile::TempDir,
    pub(super) pico: PathBuf,
}

impl ControlProbe {
    /// Write the probe and compile it against the real zenoh-pico. A probe that does not build is
    /// a hard failure, never a skip.
    pub(super) fn build() -> Self {
        let dir = tempfile::tempdir().expect("a directory for the probe");
        let src = dir.path().join(PROBE_FILE);
        std::fs::write(&src, PROBE_SRC).expect("write the probe");
        let pico = compile_pico_source(
            &src,
            dir.path(),
            &zenoh_pico_include_dirs(),
            &zenoh_pico_library_dir(),
            "zenohpico",
        )
        .unwrap_or_else(|diag| {
            panic!("the probe does not build against the real zenoh-pico\n{diag}")
        });
        Self { _dir: dir, pico }
    }
}

/// One running probe: its stdin, the lines of its stdout as they come, and the tail of its stderr.
pub(super) struct Probe {
    pub(super) label: String,
    guard: ChildGuard,
    stdin: ChildStdin,
    lines: Receiver<String>,
    transcript: Arc<Mutex<Vec<String>>>,
    stderr: Arc<Mutex<VecDeque<String>>>,
}

impl Probe {
    /// Start `exe` with `args` and return once it has printed `ready`.
    pub(super) fn spawn(exe: &Path, args: &[&str], label: String) -> Result<Self, String> {
        let mut child = Command::new(exe)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("{label}: cannot start {}: {e}", exe.display()))?;
        let stdin = child.stdin.take().expect("a piped stdin");
        let stdout = child.stdout.take().expect("a piped stdout");
        let stderr = child.stderr.take().expect("a piped stderr");
        let (tx, lines) = channel();
        let transcript = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&transcript);
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                kept.lock().expect("the transcript lock").push(line.clone());
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        let tail = Arc::new(Mutex::new(VecDeque::new()));
        let kept = Arc::clone(&tail);
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                let mut tail = kept.lock().expect("the stderr lock");
                if tail.len() == STDERR_TAIL {
                    tail.pop_front();
                }
                tail.push_back(line);
            }
        });
        let mut probe = Self {
            label: label.clone(),
            guard: ChildGuard::wrap(label, child),
            stdin,
            lines,
            transcript,
            stderr: tail,
        };
        probe.wait_for("ready", Duration::from_secs(30))?;
        Ok(probe)
    }

    /// Why this probe failed, with what it printed.
    fn failure(&self, why: &str) -> String {
        let transcript = self.transcript.lock().expect("the transcript lock");
        let from = transcript.len().saturating_sub(40);
        let stderr = self.stderr.lock().expect("the stderr lock");
        format!(
            "{}: {why}\n--- its last stdout lines ---\n{}\n--- its last stderr lines ---\n{}",
            self.label,
            transcript[from..].join("\n"),
            stderr.iter().cloned().collect::<Vec<_>>().join("\n")
        )
    }

    pub(super) fn send(&mut self, command: &str) -> Result<(), String> {
        writeln!(self.stdin, "{command}")
            .and_then(|()| self.stdin.flush())
            .map_err(|e| self.failure(&format!("cannot be told `{command}`: {e}")))
    }

    /// The next line that starts with `prefix`, within `within`. A line that starts with `error`
    /// ends the wait.
    pub(super) fn wait_for(&mut self, prefix: &str, within: Duration) -> Result<String, String> {
        let deadline = Instant::now() + within;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.lines.recv_timeout(left) {
                Ok(line) if line.starts_with(prefix) => return Ok(line),
                Ok(line) if line.starts_with("error") => {
                    return Err(
                        self.failure(&format!("answered `{line}` where `{prefix}` was awaited"))
                    )
                }
                Ok(_) => {}
                Err(RecvTimeoutError::Timeout) => {
                    return Err(
                        self.failure(&format!("printed no `{prefix}` line within {within:?}"))
                    )
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(self.failure(&format!("ended before printing `{prefix}`")))
                }
            }
        }
    }

    pub(super) fn ask(
        &mut self,
        command: &str,
        prefix: &str,
        within: Duration,
    ) -> Result<String, String> {
        self.send(command)?;
        self.wait_for(prefix, within)
    }

    /// What the subscriber has received so far.
    pub(super) fn report(&mut self) -> Result<Report, String> {
        let lines = self.report_lines()?;
        Report::parse(&lines).map_err(|why| self.failure(&why))
    }

    /// The lines of the subscriber's report, without its closing `end`.
    pub(super) fn report_lines(&mut self) -> Result<Vec<String>, String> {
        self.send("report")?;
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut lines = Vec::new();
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.lines.recv_timeout(left) {
                Ok(line) if line == "end" => break,
                Ok(line) => lines.push(line),
                Err(_) => return Err(self.failure("did not finish its report")),
            }
        }
        Ok(lines)
    }

    /// How the probe's process ended, if it ends within `within`; `None` while it still runs.
    pub(super) fn exited(&mut self, within: Duration) -> Option<ExitStatus> {
        let deadline = Instant::now() + within;
        loop {
            if let Ok(Some(status)) = self.guard.child_mut().try_wait() {
                return Some(status);
            }
            if Instant::now() >= deadline {
                return None;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Ask the probe to end, and end it if it does not within five seconds.
    pub(super) fn quit(mut self) {
        let _ = writeln!(self.stdin, "quit").and_then(|()| self.stdin.flush());
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if matches!(self.guard.child_mut().try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// `key=value` out of a line of the probe's.
pub(super) fn field<T: std::str::FromStr>(line: &str, key: &str) -> Option<T> {
    line.split_whitespace()
        .find_map(|word| word.strip_prefix(key)?.strip_prefix('=')?.parse().ok())
}

pub(super) fn need<T: std::str::FromStr>(line: &str, key: &str) -> Result<T, String> {
    field(line, key).ok_or_else(|| format!("`{line}` carries no `{key}=`"))
}

/// The number of the last sample of a stream the publisher put `sent` samples on, -1 for none.
pub(super) fn last_number(sent: u64) -> i64 {
    i64::try_from(sent).unwrap_or(i64::MAX) - 1
}

/// The publisher's `stream` matches the subscriber within 15 seconds; an error naming `run`
/// when it does not.
pub(super) fn expect_match(publisher: &mut Probe, stream: &str, run: &str) -> Result<(), String> {
    let line = publisher.ask(
        &format!("match {stream} 15000"),
        "match",
        Duration::from_secs(20),
    )?;
    if line.ends_with(" 1") {
        Ok(())
    } else {
        Err(format!(
            "{run}: the {stream} publisher's matching status never turned true within 15 s \
             (`{line}`): the subscriber's declaration did not reach it through the relay, and a \
             zenoh-pico publisher drops every put until it does"
        ))
    }
}

/// What a subscriber received on one stream.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Rx {
    pub(super) received: u64,
    pub(super) first: i64,
    pub(super) last: i64,
    /// Samples whose number was not above the last one received: a duplicate or a reorder.
    pub(super) disorder: u64,
    pub(super) gaps: u64,
    /// The number of the first sample after the latest gap, -1 for none.
    pub(super) last_gap_at: i64,
}

impl Rx {
    /// How many samples the subscriber should account for, from the first it received to the
    /// last: each one received or reported missed.
    pub(super) fn span(&self) -> i64 {
        if self.received == 0 {
            0
        } else {
            self.last - self.first + 1
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Report {
    pub(super) drop: Rx,
    pub(super) block: Rx,
    pub(super) rel: Rx,
    pub(super) be: Rx,
    /// What the `rel` subscriber's sample-miss listener was told, in samples and in calls.
    pub(super) missed: u64,
    pub(super) miss_events: u64,
}

impl Report {
    fn parse(lines: &[String]) -> Result<Self, String> {
        let mut report = Self::default();
        for line in lines {
            if line.starts_with("missed ") {
                report.missed = need(line, "total")?;
                report.miss_events = need(line, "events")?;
                continue;
            }
            let Some(rest) = line.strip_prefix("stream ") else {
                continue;
            };
            let rx = Rx {
                received: need(line, "received")?,
                first: need(line, "first")?,
                last: need(line, "last")?,
                disorder: need(line, "disorder")?,
                gaps: need(line, "gaps")?,
                last_gap_at: need(line, "last_gap_at")?,
            };
            match rest.split_whitespace().next() {
                Some("drop") => report.drop = rx,
                Some("block") => report.block = rx,
                Some("rel") => report.rel = rx,
                Some("be") => report.be = rx,
                // The 64-byte streams are read by the measurement that runs them.
                Some("drop64" | "block64") => {}
                _ => return Err(format!("a report line of no stream: `{line}`")),
            }
        }
        Ok(report)
    }

    /// Everything counted, so a report that moved is told from one that did not.
    fn total(&self) -> u64 {
        self.drop.received
            + self.block.received
            + self.rel.received
            + self.be.received
            + self.missed
    }
}

/// Read the subscriber until `done` holds, or until nothing it counts has moved for three seconds,
/// or `within` has passed; the last report either way.
pub(super) fn settle(
    sub: &mut Probe,
    done: impl Fn(&Report) -> bool,
    within: Duration,
) -> Result<Report, String> {
    let start = Instant::now();
    let mut last = sub.report()?;
    let mut moved = Instant::now();
    loop {
        if done(&last) || start.elapsed() >= within || moved.elapsed() >= Duration::from_secs(3) {
            return Ok(last);
        }
        std::thread::sleep(Duration::from_millis(200));
        let now = sub.report()?;
        if now.total() != last.total() {
            moved = Instant::now();
        }
        last = now;
    }
}

/// Read the subscriber until `done` holds; an error when it does not within `within`.
fn wait_until(
    sub: &mut Probe,
    done: impl Fn(&Report) -> bool,
    within: Duration,
) -> Result<Report, String> {
    let deadline = Instant::now() + within;
    loop {
        let report = sub.report()?;
        if done(&report) {
            return Ok(report);
        }
        if Instant::now() >= deadline {
            return Err(format!("the subscriber's report stayed at {report:?}"));
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// A relay between a dialler and a listener on the loopback: every connection it accepts is
/// carried to `upstream`. It can stop reading what the dialler sends (the link fills, as one to a
/// receiver that does not read does), cut every connection it carries (both ends see it close),
/// close or reset only the dialler's end of each, leaving the listener's open and silent, or lose
/// what the dialler sends while the listener's sends still reach it.
pub(super) struct StreamProxy {
    pub(super) port: u16,
    shared: Arc<ProxyShared>,
    acceptor: Option<JoinHandle<()>>,
}

struct ProxyShared {
    upstream: u16,
    /// Whether the relay reads nothing from the dialler; a pump that holds waits on `resumed`.
    stalled: Mutex<bool>,
    resumed: Condvar,
    stop: AtomicBool,
    accepted: AtomicUsize,
    /// A handle on each socket of each connection carried, for the cut.
    live: Mutex<Vec<TcpStream>>,
    /// The dialler's end of each connection carried and what the relay does with the connection
    /// (`CARRIED`, `DIALLER_CUT`, `DIALLER_SENDS_LOST`).
    dialler_ends: Mutex<Vec<(TcpStream, Arc<AtomicU8>)>>,
}

/// A connection the relay carries both ways.
const CARRIED: u8 = 0;
/// Only the dialler's end of the connection was cut: the listener is told nothing, and what it
/// writes is read and dropped until the relay closes its end.
const DIALLER_CUT: u8 = 1;
/// What the dialler sends on the connection is read and dropped, and what the listener sends
/// still reaches the dialler: the dialler's sends fail to arrive with nothing to tell it so.
const DIALLER_SENDS_LOST: u8 = 2;

/// How often a pump that reads the listener looks at what the relay did to its connection while
/// the listener says nothing: the longest a reset dialler's end waits for the pump's handle on it.
const LOOK_EVERY: Duration = Duration::from_millis(50);

impl ProxyShared {
    /// Wait while the relay is stalled: `false` once it stops.
    fn wait_while_stalled(&self) -> bool {
        let mut stalled = self.stalled.lock().expect("the relay lock");
        while *stalled && !self.stop.load(Ordering::SeqCst) {
            stalled = self.resumed.wait(stalled).expect("the relay lock");
        }
        !self.stop.load(Ordering::SeqCst)
    }
}

impl StreamProxy {
    pub(super) fn start(upstream: u16) -> Self {
        Self::start_with_receive_buffer(upstream, None)
    }

    /// As [`Self::start`], with the relay's receive buffer for each connection it accepts set to
    /// `receive_buffer` bytes (`SO_RCVBUF` on the listener, so the window the dialler is offered
    /// is sized from it). The kernel's own buffer grows to megabytes on the loopback, which a
    /// stall of seconds at a sensor's rate never fills; a small one is filled in a fraction of a
    /// second, so the dialler's sends wait as they do on a link to a receiver that stopped reading.
    pub(super) fn start_with_receive_buffer(upstream: u16, receive_buffer: Option<usize>) -> Self {
        let listener = relay_listener(receive_buffer);
        let port = listener.local_addr().expect("the relay's address").port();
        let shared = Arc::new(ProxyShared {
            upstream,
            stalled: Mutex::new(false),
            resumed: Condvar::new(),
            stop: AtomicBool::new(false),
            accepted: AtomicUsize::new(0),
            live: Mutex::new(Vec::new()),
            dialler_ends: Mutex::new(Vec::new()),
        });
        let acceptor = {
            let shared = Arc::clone(&shared);
            std::thread::spawn(move || accept_loop(&listener, &shared))
        };
        Self {
            port,
            shared,
            acceptor: Some(acceptor),
        }
    }

    /// Stop (or resume) reading what the dialler sends.
    pub(super) fn stall(&self, stalled: bool) {
        *self.shared.stalled.lock().expect("the relay lock") = stalled;
        self.shared.resumed.notify_all();
    }

    /// Stop reading what the dialler sends for `length`, then read again; returns once it reads.
    pub(super) fn stall_for(&self, length: Duration) {
        self.stall(true);
        std::thread::sleep(length);
        self.stall(false);
    }

    /// Close both sockets of every connection carried so far, as a link that breaks does; the
    /// relay keeps accepting, so a dialler that dials again is carried again.
    pub(super) fn cut(&self) {
        for socket in self.shared.live.lock().expect("the relay lock").drain(..) {
            let _ = socket.shutdown(Shutdown::Both);
        }
    }

    /// Close the dialler's end of every connection carried so far and leave the listener's end open
    /// and silent: the listener is told nothing of the break and holds the old link until its own
    /// lease ends it, while the dialler reads the end at once and may dial again beside it. What
    /// the listener still writes on the old link is read and dropped, as a host does with what
    /// reaches a socket whose peer is gone. The listener's ends close with the relay.
    pub(super) fn cut_dialler_ends(&self) {
        for (socket, fault) in self
            .shared
            .dialler_ends
            .lock()
            .expect("the relay lock")
            .drain(..)
        {
            fault.store(DIALLER_CUT, Ordering::SeqCst);
            let _ = socket.shutdown(Shutdown::Both);
        }
    }

    /// Reset the dialler's end of every connection carried so far and leave the listener's end
    /// open and silent, as [`Self::cut_dialler_ends`] does: the dialler reads a reset in place of
    /// the stream's end, and a send it makes after fails. The relay lets go of every handle it
    /// holds on the dialler's end, the last with no linger, which is what sends the reset; the
    /// pump that reads the listener lets go of its own within `LOOK_EVERY`.
    pub(super) fn reset_dialler_ends(&self) {
        let ends: Vec<_> = self
            .shared
            .dialler_ends
            .lock()
            .expect("the relay lock")
            .drain(..)
            .collect();
        let mut live = self.shared.live.lock().expect("the relay lock");
        for (socket, fault) in ends {
            fault.store(DIALLER_CUT, Ordering::SeqCst);
            let _ = socket2::SockRef::from(&socket).set_linger(Some(Duration::ZERO));
            let names = (socket.local_addr().ok(), socket.peer_addr().ok());
            live.retain(|kept| (kept.local_addr().ok(), kept.peer_addr().ok()) != names);
            // Ends the read of the pump that reads the dialler, which writes nothing to it.
            let _ = socket.shutdown(Shutdown::Read);
        }
    }

    /// From now on lose what the dialler sends on every connection carried so far, and carry what
    /// the listener sends to it: neither end is told, the dialler's sends fail to arrive, and the
    /// listener learns of it when its lease of the dialler ends. A connection carried after this
    /// is carried both ways.
    pub(super) fn lose_dialler_sends(&self) {
        for (_, fault) in self
            .shared
            .dialler_ends
            .lock()
            .expect("the relay lock")
            .iter()
        {
            fault.store(DIALLER_SENDS_LOST, Ordering::SeqCst);
        }
    }

    /// How many connections the relay has carried.
    pub(super) fn accepted(&self) -> usize {
        self.shared.accepted.load(Ordering::SeqCst)
    }
}

impl Drop for StreamProxy {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        // Taken under the lock a stalled pump waits with, so it cannot miss the stop.
        drop(self.shared.stalled.lock().expect("the relay lock"));
        self.shared.resumed.notify_all();
        self.cut();
        // The acceptor waits in `accept`: a dial of its own ends the wait, and it reads the stop.
        let _ = TcpStream::connect((Ipv4Addr::LOCALHOST, self.port));
        if let Some(acceptor) = self.acceptor.take() {
            let _ = acceptor.join();
        }
    }
}

/// The relay's listener on the loopback, its receive buffer set before it listens when asked.
fn relay_listener(receive_buffer: Option<usize>) -> TcpListener {
    let socket = socket2::Socket::new(
        socket2::Domain::IPV4,
        socket2::Type::STREAM,
        Some(socket2::Protocol::TCP),
    )
    .expect("a socket for the relay");
    if let Some(bytes) = receive_buffer {
        socket
            .set_recv_buffer_size(bytes)
            .expect("the relay's receive buffer");
    }
    socket
        .bind(&SocketAddr::from((Ipv4Addr::LOCALHOST, 0)).into())
        .expect("bind the relay");
    socket.listen(16).expect("the relay listens");
    socket.into()
}

fn accept_loop(listener: &TcpListener, shared: &Arc<ProxyShared>) {
    for client in listener.incoming() {
        // The relay's drop dials it once to end this wait, after it has said it stops.
        if shared.stop.load(Ordering::SeqCst) {
            return;
        }
        let Ok(client) = client else {
            continue;
        };
        // A dial while the listener is not there is closed, as the listener's host would.
        let Ok(server) = TcpStream::connect((Ipv4Addr::LOCALHOST, shared.upstream)) else {
            continue;
        };
        let _ = client.set_nodelay(true);
        let _ = server.set_nodelay(true);
        let clones = (
            client.try_clone(),
            server.try_clone(),
            client.try_clone(),
            server.try_clone(),
            client.try_clone(),
        );
        let (Ok(client_keep), Ok(server_keep), Ok(client_tx), Ok(server_tx), Ok(client_end)) =
            clones
        else {
            continue;
        };
        let fault = Arc::new(AtomicU8::new(CARRIED));
        // The pump that reads the listener looks at the fault while the listener says nothing.
        let _ = server.set_read_timeout(Some(LOOK_EVERY));
        shared
            .live
            .lock()
            .expect("the relay lock")
            .extend([client_keep, server_keep]);
        shared
            .dialler_ends
            .lock()
            .expect("the relay lock")
            .push((client_end, Arc::clone(&fault)));
        shared.accepted.fetch_add(1, Ordering::SeqCst);
        let up = Arc::clone(shared);
        let up_fault = Arc::clone(&fault);
        std::thread::spawn(move || pump(client, server_tx, &up, true, &up_fault));
        let down = Arc::clone(shared);
        std::thread::spawn(move || pump(server, client_tx, &down, false, &fault));
    }
}

/// Carry bytes from `from` to `to` until either closes. The dialler's direction (`stallable`) is
/// the one the stall stops: while it holds, nothing is read from the dialler. A cut or the relay's
/// drop shuts the sockets down, which ends the read. Once only the dialler's end was cut
/// (`DIALLER_CUT`), the listener is told nothing: its end is not shut, what it writes is read and
/// dropped until the relay closes it, and the pump that reads it lets go of the dialler's end, so
/// a reset of that end is sent with the relay's last handle. Once the dialler's sends are lost
/// (`DIALLER_SENDS_LOST`), what it writes is read and dropped.
fn pump(
    mut from: TcpStream,
    to: TcpStream,
    shared: &ProxyShared,
    stallable: bool,
    fault: &AtomicU8,
) {
    let mut buf = [0u8; 64 * 1024];
    let mut to = Some(to);
    loop {
        if stallable && !shared.wait_while_stalled() {
            break;
        }
        if !stallable && fault.load(Ordering::SeqCst) == DIALLER_CUT {
            to = None;
        }
        match from.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                let state = fault.load(Ordering::SeqCst);
                if stallable && state == DIALLER_SENDS_LOST {
                    continue;
                }
                if let Some(out) = to.as_mut() {
                    if out.write_all(&buf[..n]).is_err() {
                        if state != DIALLER_CUT {
                            break;
                        }
                        to = None;
                    }
                }
            }
            Err(e)
                if matches!(
                    e.kind(),
                    ErrorKind::Interrupted | ErrorKind::WouldBlock | ErrorKind::TimedOut
                ) => {}
            Err(_) => break,
        }
    }
    if stallable && fault.load(Ordering::SeqCst) == DIALLER_CUT {
        return;
    }
    if let Some(out) = to {
        let _ = out.shutdown(Shutdown::Write);
    }
}

/// The group the publisher of a relayed run joins, and the subscriber's. Two groups, so nothing
/// reaches one member from the other but through the relay.
pub(super) const GROUP_OF_PUBLISHER: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 243);
pub(super) const GROUP_OF_SUBSCRIBER: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 244);

/// The relay's impairment of the publisher's frames: per million datagrams lost, and how long
/// each other one is held, a fixed part and a uniform jitter wider than the gap between two puts,
/// so datagrams are reordered as well.
const LOSS_PER_MILLION: u64 = 50_000;
pub(super) const DELAY_MIN_US: u64 = 1_000;
pub(super) const DELAY_JITTER_US: u64 = 6_000;

/// A number from the environment, `default` when the variable is unset. A value that is not a
/// number stops the run: a mistyped bound would otherwise run some other bound.
pub(super) fn env_number(name: &str, default: u64) -> u64 {
    match std::env::var(name) {
        Ok(text) => text
            .trim()
            .parse()
            .unwrap_or_else(|_| panic!("{name}={text:?} is not a number")),
        Err(_) => default,
    }
}

/// SplitMix64: one 64-bit state and the same sequence for the same seed on every platform.
struct SplitMix(u64);

impl SplitMix {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A number in `0..n`, 0 for an empty range.
    fn below(&mut self, n: u64) -> u64 {
        if n == 0 {
            0
        } else {
            self.next_u64() % n
        }
    }
}

/// Whether a datagram opens with a frame or a fragment, the transport messages that carry
/// samples (`commons/zenoh-protocol/src/transport/mod.rs` @ `pub const FRAME: u8 = 0x05;`). The
/// relay passes every other one untouched, so the joins through which members learn each other
/// keep the members joined and only the samples meet the faults.
fn is_data_frame(datagram: &[u8]) -> bool {
    const FRAME: u8 = 0x05;
    const FRAGMENT: u8 = 0x06;
    datagram
        .first()
        .is_some_and(|header| matches!(header & 0x1f, FRAME | FRAGMENT))
}

/// A socket that hears `group` on the loopback interface, beside the member bound to the same
/// port (`SO_REUSEADDR`, as the member sets it).
fn group_receiver(group: SocketAddrV4) -> UdpSocket {
    let raw = socket2::Socket::new(
        socket2::Domain::IPV4,
        socket2::Type::DGRAM,
        Some(socket2::Protocol::UDP),
    )
    .expect("a UDP socket");
    raw.set_reuse_address(true).expect("SO_REUSEADDR");
    raw.bind(&SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, group.port()).into())
        .expect("bind the group's port");
    let socket: UdpSocket = raw.into();
    socket
        .join_multicast_v4(group.ip(), &Ipv4Addr::LOCALHOST)
        .expect("join the group on the loopback interface");
    socket
        .set_read_timeout(Some(Duration::from_millis(1)))
        .expect("a read timeout, so the relay hands on what is due");
    socket
}

/// A socket that sends to a group out of the loopback interface, from an address of its own.
fn group_sender() -> UdpSocket {
    let raw = socket2::Socket::new(
        socket2::Domain::IPV4,
        socket2::Type::DGRAM,
        Some(socket2::Protocol::UDP),
    )
    .expect("a UDP socket");
    raw.bind(&SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0).into())
        .expect("bind a loopback address");
    raw.set_multicast_if_v4(&Ipv4Addr::LOCALHOST)
        .expect("send groups out of the loopback interface");
    raw.set_multicast_loop_v4(true)
        .expect("loop group datagrams back to this host");
    raw.set_multicast_ttl_v4(1).expect("a group TTL of one");
    raw.into()
}

/// What the relay did to the publisher's frames.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct RelayStats {
    /// Datagrams the impairment was applied to.
    pub(super) impaired: u64,
    pub(super) lost: u64,
    /// Datagrams handed on after one that arrived after them.
    pub(super) reordered: u64,
    pub(super) forwarded: u64,
}

struct RelayShared {
    impair: AtomicBool,
    stop: AtomicBool,
    stats: Mutex<RelayStats>,
}

/// One direction of the relay.
struct Leg {
    from: UdpSocket,
    /// The relay's own socket that sends into `from`'s group: what comes from it is the relay's.
    own: SocketAddr,
    out: UdpSocket,
    to: SocketAddrV4,
    impairable: bool,
    seed: u64,
}

/// A relay between two multicast groups on the loopback interface: what the publisher's member
/// sends to its group is handed to the subscriber's group, impaired while `impair` is on, and
/// what the subscriber's member sends is handed back untouched.
pub(super) struct GroupRelay {
    shared: Arc<RelayShared>,
    legs: Vec<JoinHandle<()>>,
}

impl GroupRelay {
    pub(super) fn start(publisher: SocketAddrV4, subscriber: SocketAddrV4, seed: u64) -> Self {
        let into_publisher = group_sender();
        let into_subscriber = group_sender();
        let into_publisher_from = into_publisher.local_addr().expect("the sender's address");
        let into_subscriber_from = into_subscriber.local_addr().expect("the sender's address");
        let shared = Arc::new(RelayShared {
            impair: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            stats: Mutex::new(RelayStats::default()),
        });
        let legs = [
            Leg {
                from: group_receiver(publisher),
                own: into_publisher_from,
                out: into_subscriber,
                to: subscriber,
                impairable: true,
                seed,
            },
            Leg {
                from: group_receiver(subscriber),
                own: into_subscriber_from,
                out: into_publisher,
                to: publisher,
                impairable: false,
                seed: !seed,
            },
        ];
        let legs = legs
            .into_iter()
            .map(|leg| {
                let shared = Arc::clone(&shared);
                std::thread::spawn(move || relay_leg(&leg, &shared))
            })
            .collect();
        Self { shared, legs }
    }

    pub(super) fn impair(&self, on: bool) {
        self.shared.impair.store(on, Ordering::SeqCst);
    }

    pub(super) fn stats(&self) -> RelayStats {
        *self.shared.stats.lock().expect("the relay's counts")
    }
}

impl Drop for GroupRelay {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        for leg in self.legs.drain(..) {
            let _ = leg.join();
        }
    }
}

/// Hand each datagram of `leg.from` on to `leg.to` when it is due: at once, or, for a frame of
/// the publisher's while the impairment is on, after a delay or never.
fn relay_leg(leg: &Leg, shared: &RelayShared) {
    let mut rng = SplitMix(leg.seed);
    let mut queue: BinaryHeap<Reverse<(Instant, u64, Vec<u8>)>> = BinaryHeap::new();
    let mut buf = [0u8; 65_536];
    let mut arrivals = 0u64;
    let mut latest_sent: Option<u64> = None;
    while !shared.stop.load(Ordering::SeqCst) {
        match leg.from.recv_from(&mut buf) {
            Ok((n, source)) if source != leg.own => {
                let index = arrivals;
                arrivals += 1;
                let datagram = buf[..n].to_vec();
                let mut due = Instant::now();
                if leg.impairable
                    && shared.impair.load(Ordering::SeqCst)
                    && is_data_frame(&datagram)
                {
                    let mut stats = shared.stats.lock().expect("the relay's counts");
                    stats.impaired += 1;
                    if rng.below(1_000_000) < LOSS_PER_MILLION {
                        stats.lost += 1;
                        continue;
                    }
                    due += Duration::from_micros(DELAY_MIN_US + rng.below(DELAY_JITTER_US));
                }
                queue.push(Reverse((due, index, datagram)));
            }
            Ok(_) => {}
            Err(e)
                if matches!(
                    e.kind(),
                    ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                ) => {}
            Err(_) => break,
        }
        let now = Instant::now();
        while queue.peek().is_some_and(|Reverse((due, _, _))| *due <= now) {
            let Some(Reverse((_, index, datagram))) = queue.pop() else {
                break;
            };
            let mut stats = shared.stats.lock().expect("the relay's counts");
            if latest_sent.is_some_and(|latest| index < latest) {
                stats.reordered += 1;
            } else {
                latest_sent = Some(index);
            }
            stats.forwarded += 1;
            let _ = leg.out.send_to(&datagram, leg.to);
        }
    }
}

/// Put one sample of `stream` at a time, until the subscriber has one: the first sample of the
/// stream it accounts from.
pub(super) fn warm_up(
    publisher: &mut Probe,
    sub: &mut Probe,
    stream: &str,
    arrived: impl Fn(&Report) -> bool,
) -> Result<(), String> {
    for _ in 0..20 {
        publisher.ask(
            &format!("put {stream} 1 0"),
            &format!("put {stream}"),
            Duration::from_secs(10),
        )?;
        if wait_until(sub, &arrived, Duration::from_millis(500)).is_ok() {
            return Ok(());
        }
    }
    Err(format!(
        "{}: no {stream} sample crossed the unimpaired link in 20 puts",
        publisher.label
    ))
}
