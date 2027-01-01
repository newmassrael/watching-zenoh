/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * One scenario of the additional features, run the same over either form of the pico library:
 * the one library (the default build) or the core and the additional library built apart
 * (docs/capi-pico-additional-library.md). The differential test
 * (crates/wz-integration-tests/tests/it/files/pico_additional_split_wire.rs) compiles it against
 * each form, runs it through a recording relay and compares what the two put on the wire.
 *
 *   additional_split_scenario <listen locator> <dial locator>
 *
 * A publishing session listens on the first locator and a subscribing one dials the second (the
 * relay in front of the first). Each session's zenoh id is fixed, so the sequence numbers derived
 * from them are the same in every run; the numbers of its entities start where the session draws.
 *
 * What it exercises, each across the boundary of the split form:
 *   - the interface version, asked of the core (zext_interface_version) and of the doors
 *     (zext_additional_interface), which agree;
 *   - why a call failed (zext_call_get_cause), told alike of what a door refuses in either form;
 *   - an end-to-end sender protecting each frame, and a receiver judging it;
 *   - a replay cache over storage the program allocates and frees itself, refused first over
 *     storage one byte short: the refusal is a string the core made, which the program drops with
 *     the core's z_string_drop;
 *   - a replay subscriber that comes later, is handed the cache's history and then live frames;
 *   - a replay subscriber let go of while its query stands, which ends the query then and there.
 *
 * Exit 0 when every check held. The profile is made up for this test and unlike any deployed one.
 */

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include <zenoh-pico.h>

#include "zext.h"
#include "zext_spi.h"

#define NAME "additional-split-scenario"
#define KEY "test/additional/reading"
#define SUFFIX "/history"
#define DEPTH 4
#define SENT_BEFORE 6
#define LIVE 3
#define HANDED (DEPTH + LIVE)
#define FRAME_MAX 24
#define PUBLISHER_ROWS 4
#define KEPT_KEY "test/additional/kept"
#define KEPT_REPLAY_KEY KEPT_KEY SUFFIX

/* Fixed, so that the wire is the same in every run of either form, but for where a session's entities
 * are numbered from. */
#define PUBLISHER_ZID "5a5a5a5a-0000-4000-8000-000000000001"
#define SUBSCRIBER_ZID "5a5a5a5a-0000-4000-8000-000000000002"

static const char *const PROFILE =
    "{\"name\": \"split-scenario-frame\","
    " \"fields\": ["
    "  {\"name\": \"crc\", \"bytes\": 4},"
    "  {\"name\": \"counter\", \"bytes\": 2},"
    "  {\"name\": \"length\", \"bytes\": 2}],"
    " \"crc\": {\"field\": \"crc\", \"width\": 32, \"poly\": \"0x1EDC6F41\", \"init\": \"0xFFFFFFFF\","
    "          \"refin\": true, \"refout\": true, \"xorout\": \"0xFFFFFFFF\","
    "          \"cover\": [\"counter\", \"length\", \"@payload\"]},"
    " \"length\": {\"field\": \"length\", \"counts\": \"frame\"},"
    " \"counter\": {\"field\": \"counter\", \"max_gap\": 3, \"timeout_ms\": 60000}}";

static int checks = 0;
static int failures = 0;

#define CHECK(cond, ...)                                     \
    do {                                                     \
        checks++;                                            \
        if (!(cond)) {                                       \
            failures++;                                      \
            printf("%s: FAIL at line %d: ", NAME, __LINE__); \
            printf(__VA_ARGS__);                             \
            printf("\n");                                    \
        }                                                    \
    } while (0)

static int finish(void) {
    printf("%s: %d check(s), %d failure(s)\n", NAME, checks, failures);
    return failures == 0 ? 0 : 1;
}

static struct {
    z_owned_mutex_t lock;
    int count;
    int extra;
    int from_replay[HANDED];
    uint8_t status[HANDED];
    uint64_t counter[HANDED];
    int context_dropped;
} handed;

static int payload_of(unsigned long long n, char *out, size_t cap) { return snprintf(out, cap, "value-%llu", n); }

static void on_frame(const zext_replay_sample_t *sample, void *context) {
    (void)context;
    z_mutex_lock(z_mutex_loan_mut(&handed.lock));
    if (handed.count < HANDED) {
        int n = handed.count++;
        handed.from_replay[n] = sample->from_replay;
        handed.status[n] = sample->judged ? sample->verdict->status : 0xFF;
        handed.counter[n] = sample->verdict->counter;
    } else {
        handed.extra++;
    }
    z_mutex_unlock(z_mutex_loan_mut(&handed.lock));
}

/* A subscriber's storage is the program's again only in the drop of its closure, not when
 * zext_replay_subscriber_drop returned: the context is that storage, freed here. */
static void free_storage(void *context) {
    free(context);
}

static void on_context_drop(void *context) {
    free(context);
    z_mutex_lock(z_mutex_loan_mut(&handed.lock));
    handed.context_dropped++;
    z_mutex_unlock(z_mutex_loan_mut(&handed.lock));
}

static int context_dropped_once(void) {
    int n = 0;
    for (int i = 0; i < 1000 && n == 0; i++) {
        z_mutex_lock(z_mutex_loan_mut(&handed.lock));
        n = handed.context_dropped;
        z_mutex_unlock(z_mutex_loan_mut(&handed.lock));
        if (n == 0) z_sleep_ms(10);
    }
    return n == 1;
}

static int handed_count(void) {
    z_mutex_lock(z_mutex_loan_mut(&handed.lock));
    int n = handed.count;
    z_mutex_unlock(z_mutex_loan_mut(&handed.lock));
    return n;
}

/* A refusal a door wrote: a string the core made, dropped here with the core's z_string_drop.
 * Whether one was written is returned. */
static int drop_refusal(z_owned_string_t *refusal) {
    if (!z_internal_string_check(refusal)) return 0;
    z_string_drop(z_string_move(refusal));
    return 1;
}

/* How many calls failed on this thread, and what the last one answered. */
static uint32_t failures_told(z_result_t *result) {
    zext_call_cause_t cause = {.struct_size = sizeof(zext_call_cause_t)};
    CHECK(zext_call_get_cause(&cause) == Z_OK, "the library does not tell why a call failed");
    if (result != NULL) *result = cause.result;
    return cause.serial;
}

/* The calls since `before` were one failure, of `code`: a door's refusal is counted once, as the
 * program's call, and what the door calls of the core is not. */
static void check_one_failure(uint32_t before, z_result_t code, const char *what) {
    z_result_t told = Z_OK;
    uint32_t now = failures_told(&told);
    CHECK(now - before == 1 && told == code, "%s: %u failure(s) were told, the last %d, not one of %d", what,
          (unsigned)(now - before), (int)told, (int)code);
}

/* The last call that failed on this thread was refused for storage `bytes` short: what the door's
 * library found is told by the core as the core tells its own. */
static void check_short_storage(int32_t bytes, const char *what) {
    zext_call_cause_t cause = {.struct_size = sizeof(zext_call_cause_t)};
    CHECK(zext_call_get_cause(&cause) == Z_OK, "the library does not tell why a call failed");
    CHECK(cause.kind == ZEXT_CAUSE_SHORT_STORAGE && cause.native == bytes,
          "%s: the cause is %u of %d, not storage %d byte(s) short", what, (unsigned)cause.kind, (int)cause.native,
          (int)bytes);
}

/* The replay query the publishing session keeps and does not answer, so that it stands until the one
 * who asked it ends it, and how often the program's time base was let go of. */
static struct {
    z_owned_mutex_t lock;
    z_owned_query_t query;
    int asked;
    int time_dropped;
} kept;

static void on_kept_query(z_loaned_query_t *query, void *context) {
    (void)context;
    z_mutex_lock(z_mutex_loan_mut(&kept.lock));
    if (kept.asked++ == 0) z_query_clone(&kept.query, query);
    z_mutex_unlock(z_mutex_loan_mut(&kept.lock));
}

/* The program's time stands still, so no deadline of the subscriber's passes by it. */
static uint64_t still_time(void *context) {
    (void)context;
    return 1000000;
}

static void on_time_dropped(void *context) {
    (void)context;
    z_mutex_lock(z_mutex_loan_mut(&kept.lock));
    kept.time_dropped++;
    z_mutex_unlock(z_mutex_loan_mut(&kept.lock));
}

/* Whether *count comes to one within ten seconds. */
static int comes_to_one(const int *count) {
    for (int i = 0; i < 1000; i++) {
        z_mutex_lock(z_mutex_loan_mut(&kept.lock));
        int now = *count;
        z_mutex_unlock(z_mutex_loan_mut(&kept.lock));
        if (now == 1) return 1;
        z_sleep_ms(10);
    }
    return 0;
}

/* A subscriber let go of ends the query it asked: its hold of the program's time base, which the query
 * keeps as long as it stands, goes with it, and not a minute later at the query's deadline. */
static void check_a_query_ends_with_its_subscriber(const z_loaned_session_t *session) {
    size_t place_len = 0;
    CHECK(zext_time_base_storage_size(&place_len) == Z_OK, "zext_time_base_storage_size");
    void *place = malloc(place_len);
    CHECK(place != NULL, "no memory for %zu bytes of the time base's", place_len);
    zext_time_base_t calls = {.struct_size = sizeof(zext_time_base_t)};
    calls.now_ns = still_time;
    calls.drop = on_time_dropped;
    zext_owned_time_base_t time_base;
    CHECK(zext_time_base_new_in(&time_base, place, place_len, &calls) == Z_OK, "the program's time base was refused");

    z_owned_string_t refusal;
    zext_owned_e2e_receiver_t receiver;
    z_result_t rc = zext_e2e_receiver_new(&receiver, PROFILE, NULL, NULL, &refusal);
    drop_refusal(&refusal);
    CHECK(rc == Z_OK, "the second receiver was refused (rc %d)", (int)rc);
    zext_replay_subscriber_options_t options = {.struct_size = sizeof(zext_replay_subscriber_options_t)};
    zext_replay_subscriber_options_default(&options);
    options.slot_count = PUBLISHER_ROWS;
    options.depth = DEPTH;
    options.progress_ms = 60000;
    options.round_ms = 60000;
    options.time_base = zext_time_base_loan(&time_base);
    size_t rows_len = 0;
    CHECK(zext_replay_subscriber_storage_size(&options, &rows_len) == Z_OK, "zext_replay_subscriber_storage_size");
    void *rows = malloc(rows_len);
    CHECK(rows != NULL, "no memory for %zu bytes of the subscriber's", rows_len);
    zext_owned_closure_replay_sample_t no_frames;
    CHECK(zext_closure_replay_sample(&no_frames, on_frame, free_storage, rows) == Z_OK, "zext_closure_replay_sample");
    z_view_keyexpr_t ke;
    z_view_keyexpr_from_str(&ke, KEPT_KEY);
    zext_owned_replay_subscriber_t subscriber;
    rc = zext_replay_subscriber_new_in(&subscriber, rows, rows_len, session, z_view_keyexpr_loan(&ke), SUFFIX,
                                       zext_e2e_receiver_move(&receiver), zext_closure_replay_sample_move(&no_frames),
                                       &options);
    CHECK(rc == Z_OK, "the second replay subscriber was refused (rc %d)", (int)rc);
    zext_time_base_drop(zext_time_base_move(&time_base));
    CHECK(comes_to_one(&kept.asked), "the publishing session was not asked once");
    CHECK(kept.time_dropped == 0, "the time base went while the subscriber held it");
    zext_replay_subscriber_drop(zext_replay_subscriber_move(&subscriber));
    CHECK(comes_to_one(&kept.time_dropped), "the query stands on past the subscriber that asked it");
    z_query_drop(z_query_move(&kept.query));
    /* The time base went, as its drop told. */
    free(place);
}

static void close_session(z_owned_session_t *session) {
    z_close(z_session_loan_mut(session), NULL);
    z_session_drop(z_session_move(session));
}

static z_result_t open_session(z_owned_session_t *session, int dial, const char *locator, const char *zid) {
    z_result_t rc = -1;
    for (int attempt = 0; attempt < (dial ? 100 : 1) && rc != Z_OK; attempt++) {
        z_owned_config_t config;
        z_config_default(&config);
        zp_config_insert(z_config_loan_mut(&config), Z_CONFIG_SESSION_ZID_KEY, zid);
        if (dial) {
            zp_config_insert(z_config_loan_mut(&config), Z_CONFIG_MODE_KEY, "client");
            zp_config_insert(z_config_loan_mut(&config), Z_CONFIG_CONNECT_KEY, locator);
        } else {
            zp_config_insert(z_config_loan_mut(&config), Z_CONFIG_LISTEN_KEY, locator);
        }
        /* No policy is stated: the forms name no `config-policy`, whose door a build that names
         * nothing leaves out as zenoh-pico's numbered config keys state none, so the replay cache
         * answers under the build's `replay-reply-shape`, one reply per sample, in both forms. */
        rc = z_open(session, z_config_move(&config), NULL);
        if (rc != Z_OK && dial) z_sleep_ms(100);
    }
    return rc;
}

static int publish(const zext_loaned_replay_publisher_t *cache, const zext_loaned_e2e_sender_t *tx, unsigned n) {
    char payload[16];
    int len = payload_of(n, payload, sizeof payload);
    uint8_t frame[FRAME_MAX];
    size_t written = 0;
    uint64_t counter = 0;
    z_owned_string_t refusal;
    z_result_t rc = zext_e2e_sender_protect(tx, 0, (const uint8_t *)payload, (size_t)len, frame, sizeof frame,
                                              &written, &counter, &refusal);
    drop_refusal(&refusal);
    if (rc != Z_OK || counter != n) return 0;
    zext_replay_dispatch_t dispatch = 0xFF;
    /* The frame's number as its time, so the cache orders the same frames the same in every run. */
    rc = zext_replay_publisher_put(cache, 0, (uint64_t)n, frame, written, ZEXT_REPLAY_SEND_PERIODIC, &dispatch);
    return rc == Z_OK && dispatch == ZEXT_REPLAY_SENT;
}

/* The subscriber's phase, or 255 when the call is refused. */
static unsigned phase_of(const zext_loaned_replay_subscriber_t *subscriber) {
    zext_replay_round_phase_t phase;
    return zext_replay_subscriber_get_phase(subscriber, &phase) == Z_OK ? (unsigned)phase : 255u;
}

static int poll_until(const zext_loaned_replay_subscriber_t *subscriber, int phase, int count) {
    for (int i = 0; i < 1000; i++) {
        zext_replay_subscriber_poll(subscriber);
        if ((phase < 0 || phase_of(subscriber) == (unsigned)phase) && handed_count() >= count) return 1;
        z_sleep_ms(10);
    }
    return 0;
}

int main(int argc, char **argv) {
    if (argc != 3) {
        printf("usage: %s <listen locator> <dial locator>\n", argv[0]);
        return 2;
    }
    const char *listen = argv[1];
    const char *dial = argv[2];
    z_mutex_init(&handed.lock);
    z_mutex_init(&kept.lock);
    z_internal_query_null(&kept.query);

    /* ---- The interface: the core's version, and the doors', which run over it. */
    zext_interface_version_t core_version;
    core_version.struct_size = sizeof core_version;
    CHECK(zext_interface_version(&core_version) == Z_OK, "the core did not answer its interface version");
    zext_interface_version_t needed;
    needed.struct_size = sizeof needed;
    CHECK(zext_additional_interface(&needed) == Z_OK, "the doors do not run over this core");
    CHECK(needed.major == core_version.major && needed.minor <= core_version.minor,
          "the doors need %u.%u and the core is %u.%u", (unsigned)needed.major, (unsigned)needed.minor,
          (unsigned)core_version.major, (unsigned)core_version.minor);
    CHECK(zext_interface_major_3() == ZEXT_INTERFACE_MAJOR, "the major version's function answers %u",
          (unsigned)zext_interface_major_3());

    z_view_keyexpr_t ke;
    z_view_keyexpr_from_str(&ke, KEY);
    z_owned_string_t refusal;

    /* ---- The publishing side. */
    z_owned_session_t pub_session;
    z_result_t rc = open_session(&pub_session, 0, listen, PUBLISHER_ZID);
    CHECK(rc == Z_OK, "the publishing session did not open on %s (rc %d)", listen, (int)rc);
    if (rc != Z_OK) return finish();
    z_owned_publisher_t publisher;
    rc = z_declare_publisher(z_session_loan(&pub_session), &publisher, z_view_keyexpr_loan(&ke), NULL);
    CHECK(rc == Z_OK, "z_declare_publisher (rc %d)", (int)rc);
    if (rc != Z_OK) {
        close_session(&pub_session);
        return finish();
    }

    zext_owned_e2e_sender_t sender;
    rc = zext_e2e_sender_new(&sender, PROFILE, "{}", NULL, &refusal);
    drop_refusal(&refusal);
    CHECK(rc == Z_OK, "the sender was refused (rc %d)", (int)rc);
    if (rc == Z_OK) {
        /* A call's refusal is a sentence of the library that holds the doors, told as a string of the
         * core's over it: read here and dropped by the core. */
        uint8_t frame[FRAME_MAX];
        size_t written = 0;
        uint32_t failed = failures_told(NULL);
        rc = zext_e2e_sender_protect(zext_e2e_sender_loan(&sender), 9, NULL, 0, frame, sizeof frame, &written, NULL,
                                     &refusal);
        CHECK(rc == Z_EINVAL, "a stream the sender has not was not refused (rc %d)", (int)rc);
        const char *why = z_string_data(z_string_loan(&refusal));
        CHECK(why != NULL && strlen(why) == z_string_len(z_string_loan(&refusal)) && strlen(why) > 0,
              "the refusal is no C string");
        CHECK(drop_refusal(&refusal), "the refused frame wrote no refusal");
        check_one_failure(failed, Z_EINVAL, "the refused frame");
    }

    zext_replay_shape_t shape = {.struct_size = sizeof(zext_replay_shape_t)};
    shape.frame_max = FRAME_MAX;
    shape.depth = DEPTH;
    shape.instances = 1;
    size_t storage_len = 0;
    CHECK(zext_replay_publisher_storage_size(&shape, &storage_len) == Z_OK && storage_len > 0,
          "no storage size for the cache's shape");
    /* The program's storage: allocated and freed here, never by either library. */
    uint8_t *storage = storage_len > 0 ? (uint8_t *)malloc(storage_len) : NULL;
    zext_owned_replay_publisher_t cache;
    zext_internal_replay_publisher_null(&cache);
    if (storage != NULL) {
        zext_owned_replay_publisher_t short_cache;
        uint32_t failed = failures_told(NULL);
        rc = zext_replay_publisher_new_in(&short_cache, storage, storage_len - 1, z_session_loan(&pub_session),
                                          z_publisher_loan(&publisher), &shape, &refusal);
        CHECK(rc == Z_EINVAL, "a cache over storage one byte short was not refused (rc %d)", (int)rc);
        CHECK(!drop_refusal(&refusal), "the code says it, and no refusal is written");
        check_one_failure(failed, Z_EINVAL, "the refused cache");
        check_short_storage(1, "the refused cache");
        zext_replay_publisher_drop(zext_replay_publisher_move(&short_cache));
        rc = zext_replay_publisher_new_in(&cache, storage, storage_len, z_session_loan(&pub_session),
                                          z_publisher_loan(&publisher), &shape, &refusal);
        drop_refusal(&refusal);
        CHECK(rc == Z_OK, "the cache was refused (rc %d)", (int)rc);
    }

    if (zext_internal_e2e_sender_check(&sender) && zext_internal_replay_publisher_check(&cache)) {
        const zext_loaned_e2e_sender_t *tx = zext_e2e_sender_loan(&sender);
        const zext_loaned_replay_publisher_t *pub_cache = zext_replay_publisher_loan(&cache);
        for (unsigned n = 0; n < SENT_BEFORE; n++) CHECK(publish(pub_cache, tx, n), "frame %u was not put", n);
        rc = zext_replay_publisher_serve(pub_cache, z_view_keyexpr_loan(&ke), SUFFIX, NULL, &refusal);
        drop_refusal(&refusal);
        CHECK(rc == Z_OK, "the cache does not serve (rc %d)", (int)rc);
        z_view_keyexpr_t kept_ke;
        z_view_keyexpr_from_str(&kept_ke, KEPT_REPLAY_KEY);
        z_owned_closure_query_t on_query;
        z_closure_query(&on_query, on_kept_query, NULL, NULL);
        z_owned_queryable_t keeps;
        rc = z_declare_queryable(z_session_loan(&pub_session), &keeps, z_view_keyexpr_loan(&kept_ke),
                                 z_closure_query_move(&on_query), NULL);
        CHECK(rc == Z_OK, "z_declare_queryable (rc %d)", (int)rc);

        /* ---- The subscribing side, which comes later, through the relay. */
        z_owned_session_t sub_session;
        rc = open_session(&sub_session, 1, dial, SUBSCRIBER_ZID);
        CHECK(rc == Z_OK, "the subscribing session did not open to %s (rc %d)", dial, (int)rc);
        if (rc == Z_OK) {
            zext_owned_e2e_receiver_t receiver;
            rc = zext_e2e_receiver_new(&receiver, PROFILE, NULL, NULL, &refusal);
            drop_refusal(&refusal);
            CHECK(rc == Z_OK, "the receiver was refused (rc %d)", (int)rc);
            zext_replay_subscriber_options_t options = {.struct_size = sizeof(zext_replay_subscriber_options_t)};
            zext_replay_subscriber_options_default(&options);
            options.slot_count = PUBLISHER_ROWS;
            options.held_count = 8;
            options.held_cell = FRAME_MAX;
            options.depth = DEPTH;
            options.progress_ms = 3000;
            options.round_ms = 9000;
            size_t rows_len = 0;
            rc = zext_replay_subscriber_storage_size(&options, &rows_len);
            CHECK(rc == Z_OK, "zext_replay_subscriber_storage_size answered %d", (int)rc);
            void *rows = malloc(rows_len);
            CHECK(rows != NULL, "no memory for %zu bytes of the subscriber's", rows_len);
            zext_owned_closure_replay_sample_t on_frames;
            CHECK(zext_closure_replay_sample(&on_frames, on_frame, on_context_drop, rows) == Z_OK,
                  "zext_closure_replay_sample");
            zext_owned_replay_subscriber_t subscriber;
            rc = zext_replay_subscriber_new_in(&subscriber, rows, rows_len, z_session_loan(&sub_session),
                                               z_view_keyexpr_loan(&ke), SUFFIX, zext_e2e_receiver_move(&receiver),
                                               zext_closure_replay_sample_move(&on_frames), &options);
            CHECK(rc == Z_OK, "the replay subscriber was refused (rc %d)", (int)rc);
            if (rc == Z_OK) {
                const zext_loaned_replay_subscriber_t *sub = zext_replay_subscriber_loan(&subscriber);
                CHECK(poll_until(sub, ZEXT_REPLAY_ROUND_LIVE, DEPTH),
                      "the round did not end with the history handed on (phase %u, %d frames)",
                      phase_of(sub), handed_count());
                for (unsigned n = SENT_BEFORE; n < SENT_BEFORE + LIVE; n++) {
                    CHECK(publish(pub_cache, tx, n), "frame %u was not put", n);
                }
                CHECK(poll_until(sub, -1, HANDED), "%d of %d frames were handed on", handed_count(), HANDED);
                z_mutex_lock(z_mutex_loan_mut(&handed.lock));
                CHECK(handed.count == HANDED && handed.extra == 0, "%d frames were handed on, not %d",
                      handed.count + handed.extra, HANDED);
                for (int n = 0; n < handed.count; n++) {
                    uint64_t expected = (uint64_t)(SENT_BEFORE - DEPTH + n);
                    CHECK(handed.counter[n] == expected, "frame %d carried counter %llu, not %llu", n,
                          (unsigned long long)handed.counter[n], (unsigned long long)expected);
                    CHECK(handed.from_replay[n] == (n < DEPTH), "frame %d is flagged %s", n,
                          handed.from_replay[n] ? "history" : "live");
                    CHECK(handed.status[n] == (n == 0 ? ZEXT_E2E_FIRST : ZEXT_E2E_OK), "frame %d was judged %u", n,
                          (unsigned)handed.status[n]);
                }
                z_mutex_unlock(z_mutex_loan_mut(&handed.lock));
                zext_replay_subscriber_drop(zext_replay_subscriber_move(&subscriber));
            }
            CHECK(context_dropped_once(), "the subscriber did not let go of its context once");
            check_a_query_ends_with_its_subscriber(z_session_loan(&sub_session));
            close_session(&sub_session);
        }
        z_undeclare_queryable(z_queryable_move(&keeps));
    }

    zext_replay_publisher_drop(zext_replay_publisher_move(&cache));
    free(storage);
    zext_e2e_sender_drop(zext_e2e_sender_move(&sender));
    z_undeclare_publisher(z_publisher_move(&publisher));
    close_session(&pub_session);
    z_mutex_drop(z_mutex_move(&kept.lock));
    z_mutex_drop(z_mutex_move(&handed.lock));
    return finish();
}
