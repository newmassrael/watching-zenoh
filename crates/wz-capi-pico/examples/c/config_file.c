/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * A session configured from one file: zext_config_from_file reads the zenoh document
 * config_file.json5 (beside this source, or the path given as the first argument), whose mode,
 * listen endpoint and scouting go to the config's numbered keys and whose zext member names the
 * profile the session opens under.
 *
 * The program then states its own port with zp_config_insert: a key written after the file holds
 * the later value, as the file's values replace those inserted before it. Two files the library
 * refuses leave the config as the first file left it: one that does not exist, and one whose
 * name is no .json5 or .json document. A dialling session then sends a sample to a subscriber on
 * the session opened from the file.
 *
 * A relative path is resolved against the process's current directory; a program started by
 * another tool passes an absolute one.
 *
 * Built against the library with the config-document capability.
 *
 * expect-line: example-config-file: the file stated mode peer and a listen endpoint
 * expect-line: example-config-file: a sample crossed to the session opened from the file
 */

#define EXAMPLE_NAME "example-config-file"

#include <zenoh-pico.h>

#include "zext.h"

#include "example_common.h"

#define DATA_KEY "example/config-file/data"
#define SAMPLE_NAME "config_file.json5"

static ex_counter_t heard;

static void on_sample(z_loaned_sample_t *sample, void *arg) {
    (void)sample;
    (void)arg;
    ex_counter_add(&heard, 1);
}

/* The sample beside this source: the directory of __FILE__ and the sample's name. */
static void sample_path(char *out, size_t cap) {
    const char *source = __FILE__;
    const char *slash = strrchr(source, '/');
    const char *backslash = strrchr(source, '\\');
    if (backslash != NULL && (slash == NULL || backslash > slash)) slash = backslash;
    size_t dir = slash == NULL ? 0 : (size_t)(slash - source) + 1;
    snprintf(out, cap, "%.*s%s", (int)dir, source, SAMPLE_NAME);
}

/* The text the config holds under `key`, or "(none)". */
static const char *held(const z_loaned_config_t *config, uint8_t key) {
    const char *value = zp_config_get(config, key);
    return value == NULL ? "(none)" : value;
}

int main(int argc, char **argv) {
    char path[1024];
    if (argc > 1) {
        snprintf(path, sizeof path, "%s", argv[1]);
    } else {
        sample_path(path, sizeof path);
    }

    z_owned_config_t config;
    z_config_default(&config);
    z_result_t rc = zext_config_from_file(z_config_loan_mut(&config), path);
    CHECK(rc == Z_OK, "the file %s was not taken (rc %d)", path, (int)rc);
    const z_loaned_config_t *loaned = z_config_loan(&config);
    int stated = strcmp(held(loaned, Z_CONFIG_MODE_KEY), "peer") == 0 &&
                 strcmp(held(loaned, Z_CONFIG_LISTEN_KEY), "tcp/127.0.0.1:7447") == 0;
    CHECK(stated, "the config holds mode %s and listen %s", held(loaned, Z_CONFIG_MODE_KEY),
          held(loaned, Z_CONFIG_LISTEN_KEY));
    if (stated) printf("%s: the file stated mode peer and a listen endpoint\n", EXAMPLE_NAME);

    char locator[64];
    snprintf(locator, sizeof locator, "tcp/127.0.0.1:%u", ex_port());
    zp_config_insert(z_config_loan_mut(&config), Z_CONFIG_LISTEN_KEY, locator);
    CHECK(strcmp(held(z_config_loan(&config), Z_CONFIG_LISTEN_KEY), locator) == 0,
          "the insert after the file did not replace the listen endpoint");

    rc = zext_config_from_file(z_config_loan_mut(&config), "no-such-directory/config.json5");
    CHECK(rc == _Z_ERR_SYSTEM_GENERIC, "a missing file answered %d", (int)rc);
    rc = zext_config_from_file(z_config_loan_mut(&config), "config_file.c");
    CHECK(rc == Z_EINVAL, "a file that is no document answered %d", (int)rc);
    CHECK(strcmp(held(z_config_loan(&config), Z_CONFIG_LISTEN_KEY), locator) == 0 &&
              strcmp(held(z_config_loan(&config), Z_CONFIG_MODE_KEY), "peer") == 0,
          "a refused file changed the config");

    z_owned_session_t listener;
    rc = z_open(&listener, z_config_move(&config), NULL);
    CHECK(rc == Z_OK, "the session from the file did not open on %s (rc %d)", locator, (int)rc);
    if (rc != Z_OK) return ex_finish();

    ex_counter_init(&heard);
    z_owned_closure_sample_t closure;
    z_closure_sample(&closure, on_sample, NULL, NULL);
    z_view_keyexpr_t ke;
    z_view_keyexpr_from_str(&ke, DATA_KEY);
    z_owned_subscriber_t subscriber;
    CHECK(z_declare_subscriber(z_session_loan(&listener), &subscriber, z_view_keyexpr_loan(&ke),
                               z_closure_sample_move(&closure), NULL) == Z_OK,
          "z_declare_subscriber");

    z_owned_session_t dialer;
    rc = ex_open_dialer(&dialer, locator);
    CHECK(rc == Z_OK, "the dialer did not open to %s (rc %d)", locator, (int)rc);
    if (rc == Z_OK) {
        for (int i = 0; i < 400 && ex_counter_get(&heard) == 0; i++) {
            ex_put(z_session_loan(&dialer), DATA_KEY, "from-the-file", NULL);
            z_sleep_ms(25);
        }
        CHECK(ex_counter_get(&heard) > 0, "the subscriber was never handed a sample");
        if (ex_counter_get(&heard) > 0) {
            printf("%s: a sample crossed to the session opened from the file\n", EXAMPLE_NAME);
        }
        ex_close(&dialer);
    }
    z_subscriber_drop(z_subscriber_move(&subscriber));
    ex_close(&listener);
    ex_counter_drop(&heard);
    return ex_finish();
}
