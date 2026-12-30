/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * What the C examples of the pico C ABI share: the check count, a port drawn from the
 * library's random source, a put of a text, and the two ends of a session pair in one process.
 * @arm(multi-threaded)
 * And a counter a callback and the program's own thread both touch.
 * @arm-end
 *
 * Each example is one translation unit that defines EXAMPLE_NAME and includes this file
 * after <zenoh-pico.h>. It is compiled against the package's headers and linked against
 * its library in place of libzenohpico, so what it shows is what a pico program sees. Every example ends with ex_finish(), whose
 * status is 0 when every check held; the last line printed is the count either way.
 *
 * An example may state, in its leading comment, lines its run prints, one
 * " * expect-line: <line>" each: a run that exits 0 without printing each as a whole line of
 * its output has not shown what the example shows. An example that reads a file states it,
 * one " * program-arg: <path>" each, relative to the example's directory, and takes the file's
 * path as an argument: given an absolute path, it runs from any working directory.
 * An example states each capability whose functions it calls, one " * requires: <id>" each, as
 * build-statement.json names it: a package whose build has not every one does not carry the
 * example, and its release notes name it with the capabilities the build lacks.
 */

#ifndef ZEXT_EXAMPLE_COMMON_H
#define ZEXT_EXAMPLE_COMMON_H

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "example_number.h"

#ifndef EXAMPLE_NAME
#error "an example defines EXAMPLE_NAME before it includes example_common.h"
#endif

static int ex_checks = 0;
static int ex_failures = 0;

#define CHECK(cond, ...)                                              \
    do {                                                              \
        ex_checks++;                                                  \
        if (!(cond)) {                                                \
            ex_failures++;                                            \
            printf("%s: FAIL at line %d: ", EXAMPLE_NAME, __LINE__);  \
            printf(__VA_ARGS__);                                      \
            printf("\n");                                             \
        }                                                             \
    } while (0)

/* The value of the environment variable `name` in `out`, of `cap` bytes with its terminator:
 * 1 when it is set and fits, 0 otherwise, `out` then empty. MSVC holds getenv unsafe (C4996),
 * which a build with /W4 /WX refuses, so a build of its compiler reads the variable with getenv_s. */
static inline int ex_env(const char *name, char *out, size_t cap) {
    if (cap == 0) return 0;
    out[0] = '\0';
#ifdef _MSC_VER
    size_t len = 0;
    if (getenv_s(&len, out, cap, name) != 0 || len == 0) {
        out[0] = '\0';
        return 0;
    }
    return 1;
#else
    const char *value = getenv(name);
    if (value == NULL) return 0;
    size_t len = strlen(value);
    if (len >= cap) return 0;
    memcpy(out, value, len + 1);
    return 1;
#endif
}

static inline int ex_finish(void) {
    printf("%s: %d check(s), %d failure(s)\n", EXAMPLE_NAME, ex_checks, ex_failures);
    return ex_failures == 0 ? 0 : 1;
}

/* A port from the library's random source: two sessions of this process have to agree on
 * one, and a fixed number would collide with another run on the same host. */
static inline unsigned ex_port(void) { return 20000u + (unsigned)(z_random_u32() % 20000u); }

/* The listening end: a session that binds `locator` and accepts the other. */
static inline z_result_t ex_open_listener(z_owned_session_t *session, const char *locator) {
    z_owned_config_t config;
    z_config_default(&config);
    zp_config_insert(z_config_loan_mut(&config), Z_CONFIG_LISTEN_KEY, locator);
    return z_open(session, z_config_move(&config), NULL);
}

/* The dialling end: a client that connects to `locator`, retried while the listener binds. */
static inline z_result_t ex_open_dialer(z_owned_session_t *session, const char *locator) {
    z_result_t rc = -1;
    for (int attempt = 0; attempt < 100 && rc != Z_OK; attempt++) {
        z_owned_config_t config;
        z_config_default(&config);
        zp_config_insert(z_config_loan_mut(&config), Z_CONFIG_MODE_KEY, "client");
        zp_config_insert(z_config_loan_mut(&config), Z_CONFIG_CONNECT_KEY, locator);
        rc = z_open(session, z_config_move(&config), NULL);
        if (rc != Z_OK) z_sleep_ms(100);
    }
    return rc;
}

/* A member of a group: a peer that joins the multicast group `locator` names. */
static inline z_result_t ex_open_member(z_owned_session_t *session, const char *locator) {
    z_owned_config_t config;
    z_config_default(&config);
    zp_config_insert(z_config_loan_mut(&config), Z_CONFIG_MODE_KEY, "peer");
    zp_config_insert(z_config_loan_mut(&config), Z_CONFIG_LISTEN_KEY, locator);
    return z_open(session, z_config_move(&config), NULL);
}

static inline void ex_close(z_owned_session_t *session) {
    z_close(z_session_loan_mut(session), NULL);
    z_session_drop(z_session_move(session));
}

static inline z_result_t ex_put(const z_loaned_session_t *session, const char *key, const char *text,
                                z_put_options_t *options) {
    z_view_keyexpr_t ke;
    z_view_keyexpr_from_str(&ke, key);
    z_owned_bytes_t payload;
    z_bytes_copy_from_str(&payload, text);
    return z_put(session, z_view_keyexpr_loan(&ke), z_bytes_move(&payload), options);
}

#if Z_FEATURE_MULTI_THREAD == 1
/* A count a callback raises on a session thread and the program reads on its own. */
typedef struct {
    z_owned_mutex_t lock;
    int value;
} ex_counter_t;

static inline void ex_counter_init(ex_counter_t *c) {
    z_mutex_init(&c->lock);
    c->value = 0;
}

static inline void ex_counter_add(ex_counter_t *c, int n) {
    z_mutex_lock(z_mutex_loan_mut(&c->lock));
    c->value += n;
    z_mutex_unlock(z_mutex_loan_mut(&c->lock));
}

static inline int ex_counter_get(ex_counter_t *c) {
    z_mutex_lock(z_mutex_loan_mut(&c->lock));
    int value = c->value;
    z_mutex_unlock(z_mutex_loan_mut(&c->lock));
    return value;
}

static inline void ex_counter_drop(ex_counter_t *c) { z_mutex_drop(z_mutex_move(&c->lock)); }

/* Wait until `c` reaches `at_least` or `ms` milliseconds pass; whether it did. */
static inline int ex_wait_for(ex_counter_t *c, int at_least, int ms) {
    for (int waited = 0; waited < ms; waited += 10) {
        if (ex_counter_get(c) >= at_least) return 1;
        z_sleep_ms(10);
    }
    return ex_counter_get(c) >= at_least;
}

#endif

/* The text of a payload, cut to `cap - 1` bytes and NUL-terminated. */
static inline void ex_payload_text(const z_loaned_bytes_t *payload, char *out, size_t cap) {
    z_owned_string_t value;
    out[0] = '\0';
    if (z_bytes_to_string(payload, &value) != Z_OK) return;
    size_t len = z_string_len(z_string_loan(&value));
    if (len >= cap) len = cap - 1;
    memcpy(out, z_string_data(z_string_loan(&value)), len);
    out[len] = '\0';
    z_string_drop(z_string_move(&value));
}

#endif /* ZEXT_EXAMPLE_COMMON_H */
