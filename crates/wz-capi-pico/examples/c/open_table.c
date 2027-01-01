/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * A session opened from constant bytes in place of a config. The program does in one run what a
 * project does in two places:
 *
 *   1. where the device's program is built, a config document is made into a table by the host's
 *      library of tables (zext_tablegen_from_document), shown to a person as text
 *      (zext_tablegen_to_text) and printed as a const array of C, in a union with the head of a
 *      table so that it lies as one does. A project compiles it into the device's program;
 *   2. on the device, a session is opened from the table (zext_open_from), which hands it the one
 *      thing the document leaves to the device, its port, under the name the document gives it. No
 *      config text is read there. A dialling session then sends a sample to a subscriber on it.
 *
 * A document that states a secret makes no table: a secret is brought by the device as the port is
 * here. A device's program links the library it runs and not the host's; this one links both, as
 * one process may.
 *
 * Given the path of a .json5 or .json document, the program does the first of the two with it and
 * ends, so it is the build's tool as it stands.
 *
 * Built against the library with open-table, and against the host's library of tables
 * (links-library), which takes the same capabilities.
 *
 * links-library: zext_tablegen
 * expect-line: example-open-table: the text of the table names the port the device brings
 * expect-line: example-open-table: a document that states a secret made no table
 * expect-line: example-open-table: a sample crossed to the session opened from the table
 * requires: open-table
 */

#define EXAMPLE_NAME "example-open-table"

#include <zenoh-pico.h>

#include "zext_tablegen.h"
#include "zext.h"

#include "example_common.h"

#define DATA_KEY "example/open-table/data"

static const char DOCUMENT[] =
    "{ mode: \"peer\","
    "  listen: { endpoints: [\"tcp/127.0.0.1:${device:port}\"] },"
    "  scouting: { multicast: { enabled: false } },"
    "  zext: { policies: { \"send-without-link\": \"refuse\" } } }";

static ex_counter_t heard;

static void on_sample(z_loaned_sample_t *sample, void *arg) {
    (void)sample;
    (void)arg;
    ex_counter_add(&heard, 1);
}

/* The table of what the `size` bytes of `document` state, in memory that may hold any type, its
 * bytes in `len`; NULL when none was made. The caller frees it. */
static uint32_t *table_of(const char *document, size_t size, size_t *len) {
    char why[256];
    zext_tablegen_result_t rc =
        zext_tablegen_from_document(document, size, 0, NULL, 0, len, why, sizeof why);
    CHECK(rc == ZEXT_TABLEGEN_OK, "no table was made of the document (rc %d): %s", (int)rc, why);
    if (rc != ZEXT_TABLEGEN_OK) return NULL;
    uint32_t *table = (uint32_t *)malloc(*len);
    if (table == NULL) return NULL;
    rc = zext_tablegen_from_document(document, size, 0, table, *len, len, why, sizeof why);
    CHECK(rc == ZEXT_TABLEGEN_OK, "the table was not written (rc %d): %s", (int)rc, why);
    if (rc == ZEXT_TABLEGEN_OK) return table;
    free(table);
    return NULL;
}

/* Prints what the table says, then the table as an array of C for a little-endian device. 1 when the
 * text names `value`, and when `value` is NULL. */
static int print_table(const uint32_t *table, size_t len, const char *value) {
    size_t told_len = 0;
    zext_tablegen_result_t rc = zext_tablegen_to_text(table, len, NULL, 0, &told_len);
    char *told = rc == ZEXT_TABLEGEN_OK ? (char *)malloc(told_len) : NULL;
    if (told != NULL) rc = zext_tablegen_to_text(table, len, told, told_len, &told_len);
    CHECK(told != NULL && rc == ZEXT_TABLEGEN_OK, "the table was not told as text (rc %d)", (int)rc);
    if (told == NULL || rc != ZEXT_TABLEGEN_OK) {
        free(told);
        return 0;
    }
    printf("%s", told);
    int named = value == NULL || strstr(told, value) != NULL;
    free(told);

    printf("static const union {\n    uint32_t words[%u];\n    zext_open_table_t head;\n} open_table = {{",
           (unsigned)(len / sizeof *table));
    for (size_t at = 0; at < len / sizeof *table; at++) {
        printf("%s0x%08lxu,", at % 6 == 0 ? "\n    " : " ", (unsigned long)table[at]);
    }
    printf("\n}};\n");
    return named;
}

/* The first of the two alone, of the document at `path`. */
static int tool(const char *path) {
    static char document[1 << 16];
    FILE *file = fopen(path, "rb");
    CHECK(file != NULL, "the file %s did not open", path);
    if (file == NULL) return ex_finish();
    size_t size = fread(document, 1, sizeof document, file);
    int whole = size < sizeof document && ferror(file) == 0;
    fclose(file);
    CHECK(whole, "the file %s was not read whole", path);
    if (whole) {
        size_t len = 0;
        uint32_t *table = table_of(document, size, &len);
        if (table != NULL) print_table(table, len, NULL);
        free(table);
    }
    return ex_finish();
}

int main(int argc, char **argv) {
    if (argc > 1) return tool(argv[1]);

    size_t len = 0;
    uint32_t *table = table_of(DOCUMENT, strlen(DOCUMENT), &len);
    CHECK(table != NULL, "there is no table to open from");
    if (table == NULL) return ex_finish();
    int named = print_table(table, len, "${device:port}");
    CHECK(named, "the text does not name the device's port");
    if (named) printf("%s: the text of the table names the port the device brings\n", EXAMPLE_NAME);

    static const char SECRET[] =
        "{ connect: { endpoints: [\"tcp/127.0.0.1:7447#connect_private_key_base64=c2VjcmV0\"] } }";
    size_t none = 0;
    char why[256];
    zext_tablegen_result_t refused =
        zext_tablegen_from_document(SECRET, strlen(SECRET), 0, NULL, 0, &none, why, sizeof why);
    CHECK(refused == ZEXT_TABLEGEN_E_CONFIG, "a secret in the document answered %d", (int)refused);
    if (refused == ZEXT_TABLEGEN_E_CONFIG) {
        printf("%s: a document that states a secret made no table\n", EXAMPLE_NAME);
    }

    /* From here on what a device does. The table is read until the session is dropped, the port
     * during the open alone. */
    char port[8];
    snprintf(port, sizeof port, "%u", ex_port());
    char locator[64];
    snprintf(locator, sizeof locator, "tcp/127.0.0.1:%s", port);
    zext_open_value_t values[1] = {{"port", port, strlen(port)}};
    zext_open_device_t device = ZEXT_OPEN_DEVICE_INIT;
    device.values = values;
    device.value_count = 1;
    z_owned_session_t listener;
    rc = zext_open_from(&listener, (const zext_open_table_t *)(const void *)table, len, &device,
                        NULL, NULL);
    CHECK(rc == Z_OK, "the session from the table did not open on %s (rc %d)", locator, (int)rc);
    if (rc != Z_OK) {
        free(table);
        return ex_finish();
    }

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
            ex_put(z_session_loan(&dialer), DATA_KEY, "from-the-table", NULL);
            z_sleep_ms(25);
        }
        CHECK(ex_counter_get(&heard) > 0, "the subscriber was never handed a sample");
        if (ex_counter_get(&heard) > 0) {
            printf("%s: a sample crossed to the session opened from the table\n", EXAMPLE_NAME);
        }
        ex_close(&dialer);
    }
    z_subscriber_drop(z_subscriber_move(&subscriber));
    ex_close(&listener);
    ex_counter_drop(&heard);
    free(table);
    return ex_finish();
}
