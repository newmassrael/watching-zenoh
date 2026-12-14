/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * The check a release package of the pico C ABI library is held to, compiled against the
 * package's own headers and linked against its own import library
 * (scripts/lib/pico_windows_package.py --test):
 *
 *   package_check <digest> <catalog> [--every]
 *
 * 1. The library is the build the package says it is: zext_conformance_digest() equals the
 *    digest of the package's build-statement.json, which the packager wrote from the same
 *    preset the library was built from. A library of another feature set, limit or policy
 *    answers another digest.
 * 2. The configuration sample the package ships is one the library accepts: the message catalog
 *    is read by zext_message_catalog_new and declares at least one message. A catalog the
 *    library refuses prints the refusal. The catalog is lent, moved and dropped through the
 *    generic zext_loan, zext_move and zext_drop, which pick its doors by its type.
 * 3. The doors of the additional features run over the core they were built with: the version of
 *    the extension interface they need (zext_additional_interface) is the core's
 *    (zext_interface_version). In a package of one library both are that library's; in a package
 *    of two the doors are the additional library's, and the core the other's, so this holds the
 *    pair a package ships.
 * 4. A set of links is the slots it names (zext_link_set_from_slots): the dialled link's slot 0
 *    and the first group's slot 32 name bits 0 and 32, and a slot past 63 is refused, the set left
 *    as it was.
 * 5. A capability held where the build is (rest-puts, window-joins: no switch of its own) is
 *    answered by zext_capability_present as the package's header states it by ZEXT_FEATURE_*.
 * 6. The QoS and locality defaults are zenoh-pico's: the library's default priority and
 *    reliability, what it writes into each options struct a program defaults (the congestion
 *    control of a put and of a request, the priority, express, the reliability and, in a build
 *    with session-local delivery, the locality), and, with the locality door, its reading of the
 *    default locality, each held to the value zenoh-pico's own header states.
 * 7. zenoh-pico's session check (Z_FEATURE_SESSION_CHECK): a publisher and a querier that outlive
 *    their session's z_close answer a put, a delete and a get with _Z_ERR_SESSION_CLOSED rather
 *    than success into a session that sends nothing, and the refused get still drops its closure.
 *    The session listens on a loopback port of its own, with no peer; the same put before the
 *    close is the control, answering Z_OK.
 * 8. A message larger than one batch crosses in fragments and is rejoined whole
 *    (Z_FEATURE_FRAGMENTATION): a client of a listening session of this process puts a patterned
 *    payload halfway between the build's Z_BATCH_UNICAST_SIZE and Z_FRAG_MAX_SIZE, and the
 *    listener's subscriber is handed it once, every byte as sent. A put of one frame, heard first,
 *    is the control that the path delivers at all.
 * 9. The library ran every callback the checks above handed it: zext_callbacks_get_refused(), the
 *    count of callbacks a library without std leaves unrun when the threads inside callbacks fill
 *    its table, reads 0 through the DLL.
 *
 * Each check calls the doors of one capability, and zext.h declares a door only in a build that
 * has its capability, so a check runs only where the build has it: one the build leaves out is
 * printed as not run and not counted. The same program thus compiles against the headers of every
 * build. With `--every` a check the build leaves out is a failure instead: for a build whose
 * profile has every capability these checks read, where a check printed as not run would let a
 * run pass without having held it (the release library's multi-threaded build, run so on Linux by
 * the Platform workflow's `capi-examples` job).
 *
 * Exit status 0 means every check that ran held; the last line printed is the count either way.
 */

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include <zenoh-pico.h>

#include "zext.h"
/* The extension interface the additional library reaches the core by, checked here through the
 * DLL as that library would: a program has no need of it. */
#include "zext_spi.h"

#if (defined(ZEXT_FEATURE_E2E_SENDER) && ZEXT_FEATURE_E2E_SENDER == 1) ||               \
    (defined(ZEXT_FEATURE_E2E_RECEIVER) && ZEXT_FEATURE_E2E_RECEIVER == 1) ||             \
    (defined(ZEXT_FEATURE_E2E_SUPERVISION) && ZEXT_FEATURE_E2E_SUPERVISION == 1) ||       \
    (defined(ZEXT_FEATURE_INSTANCE_KEY) && ZEXT_FEATURE_INSTANCE_KEY == 1) ||             \
    (defined(ZEXT_FEATURE_MESSAGE_CATALOG) && ZEXT_FEATURE_MESSAGE_CATALOG == 1) ||       \
    (defined(ZEXT_FEATURE_REPLAY_CACHE) && ZEXT_FEATURE_REPLAY_CACHE == 1) ||               \
    (defined(ZEXT_FEATURE_TRANSFER_ENDPOINT) && ZEXT_FEATURE_TRANSFER_ENDPOINT == 1)
#define PACKAGE_CHECK_INTERFACE 1
#endif

static int checks = 0;
static int failures = 0;
static int every = 0;

#define CHECK(cond, ...)                                             \
    do {                                                             \
        checks++;                                                    \
        if (!(cond)) {                                               \
            failures++;                                              \
            printf("package-check: FAIL at line %d: ", __LINE__);    \
            printf(__VA_ARGS__);                                     \
            printf("\n");                                            \
        }                                                            \
    } while (0)

/* A check the build leaves out: printed and not counted, or, under --every, a failure. */
#define NOT_RUN(...)                                                        \
    do {                                                                    \
        if (every) {                                                        \
            checks++;                                                       \
            failures++;                                                     \
            printf("package-check: FAIL, every check asked to run: ");      \
        } else {                                                            \
            printf("package-check: ");                                      \
        }                                                                   \
        printf(__VA_ARGS__);                                                \
        printf("\n");                                                       \
    } while (0)

#if defined(ZEXT_FEATURE_MESSAGE_CATALOG) && ZEXT_FEATURE_MESSAGE_CATALOG == 1
/* The whole file as a NUL-terminated string, or NULL. */
static char *read_text(const char *path) {
    FILE *f = fopen(path, "rb");
    if (f == NULL) return NULL;
    char *text = NULL;
    size_t len = 0;
    char chunk[4096];
    size_t got;
    while ((got = fread(chunk, 1, sizeof chunk, f)) > 0) {
        char *grown = realloc(text, len + got + 1);
        if (grown == NULL) {
            free(text);
            fclose(f);
            return NULL;
        }
        text = grown;
        memcpy(text + len, chunk, got);
        len += got;
    }
    fclose(f);
    if (text == NULL) text = calloc(1, 1);
    else text[len] = '\0';
    return text;
}
#endif

/* Each options struct is filled with a pattern before the library defaults it: zenoh-pico's
 * defaults are the enums' zero values (DROP, RELIABLE, ANY), so a field the library left unwritten
 * would read as the default from zeroed storage. */
#define POISON(options) memset(&(options), 0xA5, sizeof(options))

static void check_defaults(void) {
    CHECK(z_priority_default() == Z_PRIORITY_DEFAULT && Z_PRIORITY_DEFAULT == Z_PRIORITY_DATA,
          "the default priority is %d, zenoh-pico's is %d", (int)z_priority_default(), (int)Z_PRIORITY_DATA);
#if defined(Z_FEATURE_UNSTABLE_API)
    CHECK(z_reliability_default() == Z_RELIABILITY_RELIABLE, "the default reliability is %d, zenoh-pico's is %d",
          (int)z_reliability_default(), (int)Z_RELIABILITY_RELIABLE);
#endif
    CHECK(z_locality_default() == Z_LOCALITY_ANY, "the header's default locality is %d, zenoh-pico's is %d",
          (int)z_locality_default(), (int)Z_LOCALITY_ANY);
#if defined(ZEXT_FEATURE_LOCALITY_CHECK) && ZEXT_FEATURE_LOCALITY_CHECK == 1
    CHECK(zext_locality_allows_local(z_locality_default()) && zext_locality_allows_remote(z_locality_default()),
          "the library reads the default locality as refusing the session's own or other sessions' traffic");
#endif

#if Z_FEATURE_PUBLICATION == 1
    z_put_options_t put;
    POISON(put);
    z_put_options_default(&put);
    CHECK(put.congestion_control == z_internal_congestion_control_default_push() &&
              put.priority == Z_PRIORITY_DEFAULT && !put.is_express,
          "a put defaults to congestion control %d, priority %d, express %d", (int)put.congestion_control,
          (int)put.priority, (int)put.is_express);
#if defined(Z_FEATURE_UNSTABLE_API)
    CHECK(put.reliability == Z_RELIABILITY_DEFAULT, "a put defaults to reliability %d", (int)put.reliability);
#endif
#if Z_FEATURE_LOCAL_SUBSCRIBER == 1
    CHECK(put.allowed_destination == z_locality_default(), "a put defaults to locality %d",
          (int)put.allowed_destination);
#endif

    z_delete_options_t del;
    POISON(del);
    z_delete_options_default(&del);
    CHECK(del.congestion_control == z_internal_congestion_control_default_push() &&
              del.priority == Z_PRIORITY_DEFAULT && !del.is_express,
          "a delete defaults to congestion control %d, priority %d, express %d", (int)del.congestion_control,
          (int)del.priority, (int)del.is_express);
#if defined(Z_FEATURE_UNSTABLE_API)
    CHECK(del.reliability == Z_RELIABILITY_DEFAULT, "a delete defaults to reliability %d", (int)del.reliability);
#endif
#if Z_FEATURE_LOCAL_SUBSCRIBER == 1
    CHECK(del.allowed_destination == z_locality_default(), "a delete defaults to locality %d",
          (int)del.allowed_destination);
#endif

    z_publisher_options_t pub;
    POISON(pub);
    z_publisher_options_default(&pub);
    CHECK(pub.congestion_control == z_internal_congestion_control_default_push() &&
              pub.priority == Z_PRIORITY_DEFAULT && !pub.is_express,
          "a publisher defaults to congestion control %d, priority %d, express %d", (int)pub.congestion_control,
          (int)pub.priority, (int)pub.is_express);
#if defined(Z_FEATURE_UNSTABLE_API)
    CHECK(pub.reliability == Z_RELIABILITY_DEFAULT, "a publisher defaults to reliability %d", (int)pub.reliability);
#endif
#if Z_FEATURE_LOCAL_SUBSCRIBER == 1
    CHECK(pub.allowed_destination == z_locality_default(), "a publisher defaults to locality %d",
          (int)pub.allowed_destination);
#endif
#endif

#if Z_FEATURE_QUERY == 1
    z_get_options_t get;
    POISON(get);
    z_get_options_default(&get);
    CHECK(get.congestion_control == z_internal_congestion_control_default_request() &&
              get.priority == Z_PRIORITY_DEFAULT && !get.is_express,
          "a get defaults to congestion control %d, priority %d, express %d", (int)get.congestion_control,
          (int)get.priority, (int)get.is_express);
#if Z_FEATURE_LOCAL_QUERYABLE == 1
    CHECK(get.allowed_destination == z_locality_default(), "a get defaults to locality %d",
          (int)get.allowed_destination);
#endif

    z_querier_options_t querier;
    POISON(querier);
    z_querier_options_default(&querier);
    CHECK(querier.congestion_control == z_internal_congestion_control_default_request() &&
              querier.priority == Z_PRIORITY_DEFAULT && !querier.is_express,
          "a querier defaults to congestion control %d, priority %d, express %d", (int)querier.congestion_control,
          (int)querier.priority, (int)querier.is_express);
#if Z_FEATURE_LOCAL_QUERYABLE == 1
    CHECK(querier.allowed_destination == z_locality_default(), "a querier defaults to locality %d",
          (int)querier.allowed_destination);
#endif
#endif

#if Z_FEATURE_SUBSCRIPTION == 1 && Z_FEATURE_LOCAL_SUBSCRIBER == 1
    z_subscriber_options_t sub;
    POISON(sub);
    z_subscriber_options_default(&sub);
    CHECK(sub.allowed_origin == z_locality_default(), "a subscriber defaults to locality %d", (int)sub.allowed_origin);
#endif
#if Z_FEATURE_QUERYABLE == 1 && Z_FEATURE_LOCAL_QUERYABLE == 1
    z_queryable_options_t qable;
    POISON(qable);
    z_queryable_options_default(&qable);
    CHECK(qable.allowed_origin == z_locality_default(), "a queryable defaults to locality %d",
          (int)qable.allowed_origin);
#endif
}

#if Z_FEATURE_SESSION_CHECK == 1 && Z_FEATURE_PUBLICATION == 1 && Z_FEATURE_QUERY == 1
static void on_reply(z_loaned_reply_t *reply, void *context) {
    (void)reply;
    (void)context;
}

static void on_reply_drop(void *context) { (*(int *)context)++; }

static void check_session_check(void) {
    z_owned_session_t session;
    z_result_t opened = -1;
    char locator[64];
    /* A port from the library's random source, drawn again while one is taken: a fixed number
     * would collide with another run on the same host. */
    for (int attempt = 0; attempt < 10 && opened != Z_OK; attempt++) {
        snprintf(locator, sizeof locator, "tcp/127.0.0.1:%u", 20000u + (unsigned)(z_random_u32() % 20000u));
        z_owned_config_t config;
        z_config_default(&config);
        zp_config_insert(z_config_loan_mut(&config), Z_CONFIG_LISTEN_KEY, locator);
        opened = z_open(&session, z_config_move(&config), NULL);
    }
    CHECK(opened == Z_OK, "a session listening on %s did not open (rc %d)", locator, (int)opened);
    if (opened != Z_OK) return;

    z_view_keyexpr_t ke;
    z_view_keyexpr_from_str(&ke, "package/check/session");
    z_owned_publisher_t pub;
    z_result_t pub_rc = z_declare_publisher(z_session_loan(&session), &pub, z_view_keyexpr_loan(&ke), NULL);
    CHECK(pub_rc == Z_OK, "the publisher was not declared (rc %d)", (int)pub_rc);
    z_owned_querier_t querier;
    z_result_t querier_rc = z_declare_querier(z_session_loan(&session), &querier, z_view_keyexpr_loan(&ke), NULL);
    CHECK(querier_rc == Z_OK, "the querier was not declared (rc %d)", (int)querier_rc);

    if (pub_rc == Z_OK) {
        /* The control: the same put before the close succeeds, or the refusal after it proves
         * nothing. */
        z_owned_bytes_t payload;
        z_bytes_copy_from_str(&payload, "before");
        z_result_t before = z_publisher_put(z_publisher_loan(&pub), z_bytes_move(&payload), NULL);
        CHECK(before == Z_OK, "a put on the open session answered %d", (int)before);
    }

    z_result_t closed = z_close(z_session_loan_mut(&session), NULL);
    CHECK(closed == Z_OK, "the session did not close (rc %d)", (int)closed);

    if (pub_rc == Z_OK) {
        z_owned_bytes_t payload;
        z_bytes_copy_from_str(&payload, "after");
        z_result_t put = z_publisher_put(z_publisher_loan(&pub), z_bytes_move(&payload), NULL);
        CHECK(put == _Z_ERR_SESSION_CLOSED, "a put through the closed session's publisher answered %d, zenoh-pico's %d",
              (int)put, (int)_Z_ERR_SESSION_CLOSED);
        z_result_t del = z_publisher_delete(z_publisher_loan(&pub), NULL);
        CHECK(del == _Z_ERR_SESSION_CLOSED,
              "a delete through the closed session's publisher answered %d, zenoh-pico's %d", (int)del,
              (int)_Z_ERR_SESSION_CLOSED);
        z_publisher_drop(z_publisher_move(&pub));
    }
    if (querier_rc == Z_OK) {
        /* Refused, the get still drops its closure, as zenoh-pico's does. */
        int drops = 0;
        z_owned_closure_reply_t closure;
        z_closure_reply(&closure, on_reply, on_reply_drop, &drops);
        z_result_t get = z_querier_get(z_querier_loan(&querier), NULL, z_closure_reply_move(&closure), NULL);
        CHECK(get == _Z_ERR_SESSION_CLOSED, "a get through the closed session's querier answered %d, zenoh-pico's %d",
              (int)get, (int)_Z_ERR_SESSION_CLOSED);
        CHECK(drops == 1, "the refused get dropped its closure %d time(s)", drops);
        z_querier_drop(z_querier_move(&querier));
    }
    z_session_drop(z_session_move(&session));
}
#endif

/* Check 7 needs a message larger than the session's batch and smaller than the size it rejoins. */
#if Z_FEATURE_FRAGMENTATION == 1 && Z_FEATURE_PUBLICATION == 1 && Z_FEATURE_SUBSCRIPTION == 1 && \
    Z_FEATURE_MULTI_THREAD == 1 && Z_FEATURE_LINK_TCP == 1 && Z_FRAG_MAX_SIZE > Z_BATCH_UNICAST_SIZE + 256
#define PACKAGE_CHECK_FRAGMENTS 1
/* Past one batch by half the room fragments have, so it crosses in two fragments or more and its
 * headers still fit what the receiver rejoins. */
#define FRAGMENTED_BYTES (Z_BATCH_UNICAST_SIZE + (Z_FRAG_MAX_SIZE - Z_BATCH_UNICAST_SIZE) / 2)

static uint8_t fragmented[FRAGMENTED_BYTES];

static struct {
    z_owned_mutex_t lock;
    int probes;
    int whole;
    int damaged;
} heard;

static void heard_add(int *field) {
    z_mutex_lock(z_mutex_loan_mut(&heard.lock));
    (*field)++;
    z_mutex_unlock(z_mutex_loan_mut(&heard.lock));
}

static int heard_get(const int *field) {
    z_mutex_lock(z_mutex_loan_mut(&heard.lock));
    int value = *field;
    z_mutex_unlock(z_mutex_loan_mut(&heard.lock));
    return value;
}

static void on_sample(z_loaned_sample_t *sample, void *context) {
    (void)context;
    const z_loaned_bytes_t *payload = z_sample_payload(sample);
    size_t len = z_bytes_len(payload);
    if (len != FRAGMENTED_BYTES) {
        heard_add(&heard.probes);
        return;
    }
    z_owned_slice_t slice;
    if (z_bytes_to_slice(payload, &slice) != Z_OK) {
        heard_add(&heard.damaged);
        return;
    }
    int same = z_slice_len(z_slice_loan(&slice)) == FRAGMENTED_BYTES &&
               memcmp(z_slice_data(z_slice_loan(&slice)), fragmented, FRAGMENTED_BYTES) == 0;
    z_slice_drop(z_slice_move(&slice));
    heard_add(same ? &heard.whole : &heard.damaged);
}

static z_result_t put_bytes(const z_loaned_session_t *session, const z_loaned_keyexpr_t *ke, const uint8_t *data,
                            size_t len) {
    z_owned_bytes_t payload;
    z_result_t rc = z_bytes_copy_from_buf(&payload, data, len);
    if (rc != Z_OK) return rc;
    return z_put(session, ke, z_bytes_move(&payload), NULL);
}

static void check_fragmentation(void) {
    for (size_t i = 0; i < FRAGMENTED_BYTES; i++) fragmented[i] = (uint8_t)(i * 31u + 7u);
    z_mutex_init(&heard.lock);
    heard.probes = heard.whole = heard.damaged = 0;

    z_owned_session_t listener;
    z_result_t opened = -1;
    char locator[64];
    for (int attempt = 0; attempt < 10 && opened != Z_OK; attempt++) {
        snprintf(locator, sizeof locator, "tcp/127.0.0.1:%u", 20000u + (unsigned)(z_random_u32() % 20000u));
        z_owned_config_t config;
        z_config_default(&config);
        zp_config_insert(z_config_loan_mut(&config), Z_CONFIG_LISTEN_KEY, locator);
        opened = z_open(&listener, z_config_move(&config), NULL);
    }
    CHECK(opened == Z_OK, "a session listening on %s did not open (rc %d)", locator, (int)opened);
    if (opened != Z_OK) {
        z_mutex_drop(z_mutex_move(&heard.lock));
        return;
    }
    z_view_keyexpr_t ke;
    z_view_keyexpr_from_str(&ke, "package/check/fragments");
    z_owned_closure_sample_t closure;
    z_closure_sample(&closure, on_sample, NULL, NULL);
    z_owned_subscriber_t sub;
    z_result_t sub_rc =
        z_declare_subscriber(z_session_loan(&listener), &sub, z_view_keyexpr_loan(&ke), z_closure_sample_move(&closure), NULL);
    CHECK(sub_rc == Z_OK, "the subscriber was not declared (rc %d)", (int)sub_rc);

    z_owned_session_t dialer;
    z_result_t dialed = -1;
    for (int attempt = 0; attempt < 100 && dialed != Z_OK; attempt++) {
        z_owned_config_t config;
        z_config_default(&config);
        zp_config_insert(z_config_loan_mut(&config), Z_CONFIG_MODE_KEY, "client");
        zp_config_insert(z_config_loan_mut(&config), Z_CONFIG_CONNECT_KEY, locator);
        dialed = z_open(&dialer, z_config_move(&config), NULL);
        if (dialed != Z_OK) z_sleep_ms(100);
    }
    CHECK(dialed == Z_OK, "a client of %s did not open (rc %d)", locator, (int)dialed);
    if (dialed == Z_OK && sub_rc == Z_OK) {
        const z_loaned_session_t *s = z_session_loan(&dialer);
        /* Until the subscriber's declaration has reached the client a put reaches nobody: a
         * small put, one frame, until one is heard, which is also the control that the path
         * delivers at all. */
        const uint8_t probe[] = {'p', 'r', 'o', 'b', 'e'};
        for (int i = 0; i < 400 && heard_get(&heard.probes) == 0; i++) {
            put_bytes(s, z_view_keyexpr_loan(&ke), probe, sizeof probe);
            z_sleep_ms(25);
        }
        CHECK(heard_get(&heard.probes) > 0, "the subscriber was never handed a put of one frame");
        z_result_t put = put_bytes(s, z_view_keyexpr_loan(&ke), fragmented, FRAGMENTED_BYTES);
        CHECK(put == Z_OK, "a put of %d bytes over batches of %d answered %d", (int)FRAGMENTED_BYTES,
              (int)Z_BATCH_UNICAST_SIZE, (int)put);
        for (int waited = 0; waited < 5000 && heard_get(&heard.whole) + heard_get(&heard.damaged) == 0; waited += 10) {
            z_sleep_ms(10);
        }
        CHECK(heard_get(&heard.whole) == 1 && heard_get(&heard.damaged) == 0,
              "a message of %d bytes over batches of %d arrived whole %d time(s) and damaged %d time(s)",
              (int)FRAGMENTED_BYTES, (int)Z_BATCH_UNICAST_SIZE, heard_get(&heard.whole), heard_get(&heard.damaged));
    }
    if (dialed == Z_OK) {
        z_close(z_session_loan_mut(&dialer), NULL);
        z_session_drop(z_session_move(&dialer));
    }
    if (sub_rc == Z_OK) z_subscriber_drop(z_subscriber_move(&sub));
    z_close(z_session_loan_mut(&listener), NULL);
    z_session_drop(z_session_move(&listener));
    z_mutex_drop(z_mutex_move(&heard.lock));
}
#endif

int main(int argc, char **argv) {
    if (argc == 4 && strcmp(argv[3], "--every") == 0) {
        every = 1;
    } else if (argc != 3) {
        printf("usage: package_check <digest> <catalog> [--every]\n");
        return 2;
    }

#if defined(ZEXT_FEATURE_CONFORMANCE_DIGEST) && ZEXT_FEATURE_CONFORMANCE_DIGEST == 1
    const char *digest = zext_conformance_digest();
    CHECK(digest != NULL && strcmp(digest, argv[1]) == 0,
          "the library is not the build its statement names: the library says %s, the statement %s",
          digest == NULL ? "(null)" : digest, argv[1]);
#else
    NOT_RUN("the build's digest: not run, the build states none (the statement: %s)", argv[1]);
#endif

#if defined(ZEXT_FEATURE_MESSAGE_CATALOG) && ZEXT_FEATURE_MESSAGE_CATALOG == 1
    char *text = read_text(argv[2]);
    CHECK(text != NULL, "the catalog %s could not be read", argv[2]);
    if (text != NULL) {
        zext_owned_message_catalog_t catalog;
        z_owned_string_t refusal;
        z_result_t rc = zext_message_catalog_new(&catalog, text, &refusal);
        if (z_internal_string_check(&refusal)) {
            printf("package-check: the catalog was refused: %.*s\n", (int)z_string_len(z_string_loan(&refusal)),
                   z_string_data(z_string_loan(&refusal)));
            z_string_drop(z_string_move(&refusal));
        }
        CHECK(rc == Z_OK, "zext_message_catalog_new refused the sample (rc %d)", (int)rc);
        if (rc == Z_OK) {
            size_t messages = zext_message_catalog_len(zext_loan(catalog));
            CHECK(messages > 0, "the sample catalog declares no message");
            zext_drop(zext_move(catalog));
        }
        free(text);
    }
#else
    NOT_RUN("the catalog sample: not run, the build reads no catalog (%s)", argv[2]);
#endif

#if defined(PACKAGE_CHECK_INTERFACE)
    zext_interface_version_t core_version;
    core_version.struct_size = sizeof core_version;
    CHECK(zext_interface_version(&core_version) == Z_OK, "the core does not answer its interface version");
    zext_interface_version_t needed;
    needed.struct_size = sizeof needed;
    z_result_t bound = zext_additional_interface(&needed);
    CHECK(bound == Z_OK && needed.major == core_version.major && needed.minor <= core_version.minor,
          "the doors need interface %u.%u and the core is %u.%u (rc %d)", (unsigned)needed.major,
          (unsigned)needed.minor, (unsigned)core_version.major, (unsigned)core_version.minor, (int)bound);
#else
    NOT_RUN("the extension interface: not run, the build has no additional feature");
#endif

#if defined(ZEXT_FEATURE_SWITCH_DOORS) && ZEXT_FEATURE_SWITCH_DOORS == 1
    zext_link_set_t links = {0};
    const uint8_t named[] = {0, 32};
    CHECK(zext_link_set_from_slots(&links, named, sizeof named) == Z_OK &&
              links.slots == ((uint64_t)1 | ((uint64_t)1 << 32)),
          "the set of slots 0 and 32 is 0x%llx", (unsigned long long)links.slots);
    const uint8_t past[] = {64};
    CHECK(zext_link_set_from_slots(&links, past, sizeof past) != Z_OK &&
              links.slots == ((uint64_t)1 | ((uint64_t)1 << 32)),
          "slot 64 was taken, or the refusal wrote the set");
#else
    NOT_RUN("the set of links: not run, the build has no link sets");
#endif

#if defined(ZEXT_FEATURE_CAPABILITY_QUERY) && ZEXT_FEATURE_CAPABILITY_QUERY == 1
    /* A capability held where the build is has no switch: the header states what the build is, and
     * the library answers from the form it was built in, so the two say the same. */
    CHECK(zext_capability_present(ZEXT_CAP_REST_PUTS) == (ZEXT_FEATURE_REST_PUTS == 1),
          "the library answers rest-puts %d and its header states %d",
          (int)zext_capability_present(ZEXT_CAP_REST_PUTS), (int)ZEXT_FEATURE_REST_PUTS);
    CHECK(zext_capability_present(ZEXT_CAP_WINDOW_JOINS) == (ZEXT_FEATURE_WINDOW_JOINS == 1),
          "the library answers window-joins %d and its header states %d",
          (int)zext_capability_present(ZEXT_CAP_WINDOW_JOINS), (int)ZEXT_FEATURE_WINDOW_JOINS);
#else
    NOT_RUN("the held capabilities' answers: not run, the build has no capability query");
#endif

    check_defaults();

#if Z_FEATURE_SESSION_CHECK == 1 && Z_FEATURE_PUBLICATION == 1 && Z_FEATURE_QUERY == 1
    check_session_check();
#else
    NOT_RUN("the session check: not run, the build has no session check, publication or query");
#endif

#if defined(PACKAGE_CHECK_FRAGMENTS)
    check_fragmentation();
#else
    NOT_RUN("fragmentation: not run, the build lacks fragmentation, publication, subscription, "
            "threads or tcp/, or room between its batch and the size it rejoins");
#endif

#if defined(ZEXT_FEATURE_CALLBACKS_REFUSED) && ZEXT_FEATURE_CALLBACKS_REFUSED == 1
    /* Read after the sessions above ran their callbacks, two threads at most inside one at once. */
    size_t refused = zext_callbacks_get_refused();
    CHECK(refused == 0, "the library left %u callback(s) unrun, its table of threads inside callbacks full",
          (unsigned)refused);
#else
    NOT_RUN("the callbacks left unrun: not run, the build does not count them");
#endif

    printf("package-check: %d check(s), %d failure(s)\n", checks, failures);
    return failures == 0 ? 0 : 1;
}
