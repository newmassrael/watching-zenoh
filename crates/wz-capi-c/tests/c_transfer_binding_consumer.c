/* SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * A transfer endpoint bound to a session, from a REAL C translation unit: the
 * three functions of the binding (its options' defaults, the bind, the drive)
 * compiled against wz_capi_c.h and linked against the library, as a consumer's
 * program is.
 *
 * It is compiled in the arm without zenoh-c's unstable API as well as in the
 * published one (scripts/check-capi-c-opaque-arms.sh), and what it shows there
 * no Rust test can: that the header declares the three to a program built
 * without Z_FEATURE_UNSTABLE_API, and that the library built without it
 * exports them.
 *
 * The session is a peer that listens nowhere and dials no one, so nothing here
 * waits for a network. A message moved between two bound endpoints, and how long
 * an offer on a link is awaited, are the crate's own tests
 * (src/transfer_endpoint/binding_tests.rs).
 */

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

#include "wz_capi_c.h"

static int failures = 0;

#define CHECK(cond, ...)                                                      \
    do {                                                                      \
        if (!(cond)) {                                                        \
            fprintf(stderr, "FAIL %s:%d: ", __FILE__, __LINE__);             \
            fprintf(stderr, __VA_ARGS__);                                     \
            fprintf(stderr, "\n");                                            \
            failures++;                                                       \
        }                                                                     \
    } while (0)

/* Control messages on one key and pieces on another, each piece put to the node
 * of its receiver. */
static const char PROTOCOL[] =
    "{\"name\":\"asked\",\"transfer\":{\"layouts\":{"
    "\"control\":{\"record\":[{\"name\":\"op\",\"bytes\":1},{\"name\":\"id\",\"bytes\":2},"
    "{\"name\":\"by\",\"bytes\":2},{\"name\":\"for\",\"bytes\":2},{\"name\":\"about\",\"bytes\":2},"
    "{\"name\":\"bytes\",\"bytes\":4},{\"name\":\"word\",\"bytes\":1},{\"name\":\"ms\",\"bytes\":2}]},"
    "\"chunk\":{\"record\":[{\"name\":\"id\",\"bytes\":2},{\"name\":\"at\",\"bytes\":2},"
    "{\"name\":\"end\",\"bytes\":1}]}},"
    "\"channels\":{\"control\":{\"layout\":\"control\",\"classes\":{"
    "\"offer\":{\"when\":{\"op\":1},\"roles\":{\"id\":\"id\",\"sender\":\"by\",\"receiver\":\"for\","
    "\"target\":\"about\",\"total\":\"bytes\",\"lease_ms\":\"ms\"}},"
    "\"answer\":{\"when\":{\"op\":2},\"roles\":{\"id\":\"id\",\"sender\":\"by\",\"receiver\":\"for\","
    "\"result\":\"word\",\"retry_ms\":\"ms\"}},"
    "\"end\":{\"when\":{\"op\":3},\"roles\":{\"id\":\"id\",\"sender\":\"by\",\"receiver\":\"for\",\"moved\":\"bytes\"}},"
    "\"end_answer\":{\"when\":{\"op\":4},\"roles\":{\"id\":\"id\",\"sender\":\"by\",\"receiver\":\"for\","
    "\"result\":\"word\",\"moved\":\"bytes\"}},"
    "\"abort\":{\"when\":{\"op\":5},\"roles\":{\"id\":\"id\",\"sender\":\"by\",\"receiver\":\"for\","
    "\"reason\":\"word\"}},"
    "\"abort_answer\":{\"when\":{\"op\":6},\"roles\":{\"id\":\"id\",\"sender\":\"by\",\"receiver\":\"for\"}}}},"
    "\"pieces\":{\"layout\":\"chunk\",\"to\":\"node\",\"classes\":{"
    "\"piece\":{\"roles\":{\"id\":\"id\",\"index\":\"at\",\"last\":\"end\"}}}}},"
    "\"pieces\":{\"size\":\"first\",\"order\":\"strict\"},\"id\":{\"lsb\":0,\"width\":4},"
    "\"results\":{\"accepted\":1,\"busy\":2,\"no_room\":3,\"invalid_size\":5},"
    "\"reasons\":{\"broken\":7,\"lease\":8},"
    "\"target\":{\"keys\":\"targets\"},\"total_max\":1024}}";

static const char *const KEYS[] = {"wz/c/transfer/control", "wz/c/transfer/pieces"};

/* The library's string, copied into dst and released by this program. */
static void take(z_owned_string_t *s, char *dst, size_t cap) {
    const z_loaned_string_t *loaned = z_string_loan(s);
    size_t len = z_string_len(loaned);
    size_t n = len < cap - 1 ? len : cap - 1;
    if (n > 0) {
        memcpy(dst, z_string_data(loaned), n);
    }
    dst[n] = '\0';
    z_string_drop(z_string_move(s));
}

static bool open_peer(z_owned_session_t *session) {
    z_owned_config_t config;
    CHECK(z_config_default(&config) == Z_OK, "config");
    CHECK(zc_config_insert_json5(z_loan_mut(config), "mode", "\"peer\"") == Z_OK, "mode");
    CHECK(zc_config_insert_json5(z_loan_mut(config), "scouting/multicast/enabled", "false") ==
              Z_OK,
          "scouting");
    CHECK(zc_config_insert_json5(z_loan_mut(config), "listen/endpoints", "[]") == Z_OK, "listen");
    CHECK(zc_config_insert_json5(z_loan_mut(config), "zext/policies/targeted-publication",
                                 "\"on\"") == Z_OK,
          "targeted-publication");
    z_result_t rc = z_open(session, z_move(config), NULL);
    CHECK(rc == Z_OK, "open answered %d", rc);
    return rc == Z_OK;
}

static void check_binding(const z_loaned_session_t *session) {
    char why[256];
    z_owned_string_t refusal;

    wz_capi_c_transfer_endpoint_shape_t shape;
    memset(&shape, 0, sizeof shape);
    shape.struct_size = sizeof shape;
    shape.messages = 1;
    shape.receivers = 1;
    wz_capi_c_transfer_endpoint_options_t made;
    memset(&made, 0, sizeof made);
    made.struct_size = sizeof made;
    wz_capi_c_transfer_endpoint_options_default(&made);
    made.me = 1;
    made.piece_bytes = 10;
    made.continues = 1;

    wz_capi_c_owned_transfer_endpoint_t endpoint;
    z_result_t rc = wz_capi_c_transfer_endpoint_new_in(&endpoint, NULL, 0, &shape, PROTOCOL,
                                                       &made, &refusal);
    take(&refusal, why, sizeof why);
    CHECK(rc == Z_OK, "the endpoint answered %d: %s", rc, why);
    if (rc != Z_OK) {
        return;
    }
    const wz_capi_c_loaned_transfer_endpoint_t *loaned =
        wz_capi_c_transfer_endpoint_loan(&endpoint);

    /* The defaults: no time base, which is the host's monotonic clock. */
    wz_capi_c_transfer_binding_options_t options;
    memset(&options, 0xa5, sizeof options);
    options.struct_size = sizeof options;
    wz_capi_c_transfer_binding_options_default(&options);
    CHECK(sizeof options == 40, "the options are %zu bytes", sizeof options);
    CHECK(options.struct_size == sizeof options, "the default size is %zu", options.struct_size);
    CHECK(options.time_base == NULL, "the default names a time base");
    CHECK(options.wake == NULL && options.wake_drop == NULL && options.wake_context == NULL,
          "the default names a wake");

    /* Unbound it is not driven, and a refused bind leaves it unbound. */
    uint64_t next_ms = 0;
    CHECK(wz_capi_c_transfer_endpoint_drive(loaned, &next_ms) == Z_EINVAL, "driven unbound");
    CHECK(wz_capi_c_transfer_endpoint_bind(loaned, NULL, KEYS, 2, &options, NULL) == Z_ENULL,
          "bound to no session");
    rc = wz_capi_c_transfer_endpoint_bind(loaned, session, KEYS, 1, &options, &refusal);
    take(&refusal, why, sizeof why);
    CHECK(rc == Z_EINVAL && strstr(why, "2 channels") != NULL, "one key of two: %d %s", rc, why);
    CHECK(wz_capi_c_transfer_endpoint_drive(loaned, &next_ms) == Z_EINVAL,
          "driven after a refused bind");

    rc = wz_capi_c_transfer_endpoint_bind(loaned, session, KEYS, 2, &options, &refusal);
    take(&refusal, why, sizeof why);
    CHECK(rc == Z_OK, "the bind answered %d: %s", rc, why);
    CHECK(wz_capi_c_transfer_endpoint_drive(loaned, &next_ms) == Z_OK && next_ms == UINT64_MAX,
          "an idle endpoint is driven again in %llu ms", (unsigned long long)next_ms);

    /* A message sent on a session no link is up for: the drive ends its receiver
     * as gone, says so, and awaits nothing. */
    static const uint8_t message[] = "a message longer than one piece";
    wz_capi_c_transfer_recipient_t recipient;
    memset(&recipient, 0, sizeof recipient);
    recipient.number = 2;
    memset(&recipient.node, 7, sizeof recipient.node);
    uint32_t number = UINT32_MAX;
    rc = wz_capi_c_transfer_endpoint_send(loaned, message, sizeof message, 5, &recipient, 1, NULL,
                                          &number, &refusal);
    take(&refusal, why, sizeof why);
    CHECK(rc == Z_OK, "the send answered %d: %s", rc, why);
    CHECK(wz_capi_c_transfer_endpoint_drive(loaned, &next_ms) == Z_OK, "the drive");
    CHECK(next_ms == UINT64_MAX, "an answer no node can send is awaited %llu ms",
          (unsigned long long)next_ms);
    wz_capi_c_transfer_endpoint_event_t event;
    memset(&event, 0, sizeof event);
    event.struct_size = sizeof event;
    CHECK(wz_capi_c_transfer_endpoint_next_event(loaned, &event) == Z_OK, "the end is told");
    CHECK(event.kind == WZ_CAPI_C_TRANSFER_EVENT_RECEIVER_ENDED &&
              event.end == WZ_CAPI_C_TRANSFER_END_GONE,
          "the receiver ended with %u, end %u", (unsigned)event.kind, (unsigned)event.end);
    CHECK(event.message == number, "the end is of message %u, the send named %u",
          (unsigned)event.message, (unsigned)number);

    wz_capi_c_transfer_endpoint_drop(wz_capi_c_transfer_endpoint_move(&endpoint));
    CHECK(!wz_capi_c_internal_transfer_endpoint_check(&endpoint), "dropped");
}

int main(void) {
    z_owned_session_t session;
    if (open_peer(&session)) {
        check_binding(z_loan(session));
        z_drop(z_move(session));
    }
    if (failures != 0) {
        fprintf(stderr, "%d check(s) failed\n", failures);
        return 1;
    }
    printf("c_transfer_binding_consumer: ok\n");
    return 0;
}
