/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * The check a release package of the pico C ABI library is held to, compiled against the
 * package's own headers and linked against its own import library
 * (scripts/lib/pico_windows_package.py --test):
 *
 *   package_check <digest> <catalog>
 *
 * 1. The library is the build the package says it is: zext_conformance_digest() equals the
 *    digest of the package's build-statement.json, which the packager wrote from the same
 *    preset the library was built from. A library of another feature set, limit or policy
 *    answers another digest.
 * 2. The configuration sample the package ships is one the library accepts: the message catalog
 *    is read by zext_message_catalog_new and declares at least one message. A catalog the
 *    library refuses prints the refusal.
 * 3. The doors of the additional features run over the core they were built with: the version of
 *    the extension interface they need (zext_additional_interface) is the core's
 *    (zext_interface_version). In a package of one library both are that library's; in a package
 *    of two the doors are the additional library's, and the core the other's, so this holds the
 *    pair a package ships.
 * 4. A set of links is the slots it names (zext_link_set_from_slots): the dialled link's slot 0
 *    and the first group's slot 32 name bits 0 and 32, and a slot past 63 is refused, the set left
 *    as it was.
 *
 * Each check calls the doors of one capability, and zext.h declares a door only in a build that
 * has its capability, so a check runs only where the build has it: one the build leaves out is
 * printed as not run and not counted. The same program thus compiles against the headers of every
 * build.
 *
 * Exit status 0 means every check that ran held; the last line printed is the count either way.
 */

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include <zenoh-pico.h>

#include "zext.h"

#if (defined(WZ_FEATURE_E2E_SENDER) && WZ_FEATURE_E2E_SENDER == 1) ||               \
    (defined(WZ_FEATURE_E2E_RECEIVER) && WZ_FEATURE_E2E_RECEIVER == 1) ||             \
    (defined(WZ_FEATURE_E2E_SUPERVISION) && WZ_FEATURE_E2E_SUPERVISION == 1) ||       \
    (defined(WZ_FEATURE_INSTANCE_KEY) && WZ_FEATURE_INSTANCE_KEY == 1) ||             \
    (defined(WZ_FEATURE_MESSAGE_CATALOG) && WZ_FEATURE_MESSAGE_CATALOG == 1) ||       \
    (defined(WZ_FEATURE_REPLAY_CACHE) && WZ_FEATURE_REPLAY_CACHE == 1)
#define PACKAGE_CHECK_INTERFACE 1
#endif

static int checks = 0;
static int failures = 0;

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

#if defined(WZ_FEATURE_MESSAGE_CATALOG) && WZ_FEATURE_MESSAGE_CATALOG == 1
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

int main(int argc, char **argv) {
    if (argc != 3) {
        printf("usage: package_check <digest> <catalog>\n");
        return 2;
    }

#if defined(WZ_FEATURE_CONFORMANCE_DIGEST) && WZ_FEATURE_CONFORMANCE_DIGEST == 1
    const char *digest = zext_conformance_digest();
    CHECK(digest != NULL && strcmp(digest, argv[1]) == 0,
          "the library is not the build its statement names: the library says %s, the statement %s",
          digest == NULL ? "(null)" : digest, argv[1]);
#else
    printf("package-check: the build's digest: not run, the build states none (the statement: %s)\n",
           argv[1]);
#endif

#if defined(WZ_FEATURE_MESSAGE_CATALOG) && WZ_FEATURE_MESSAGE_CATALOG == 1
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
            size_t messages = zext_message_catalog_len(zext_message_catalog_loan(&catalog));
            CHECK(messages > 0, "the sample catalog declares no message");
            zext_message_catalog_drop(zext_message_catalog_move(&catalog));
        }
        free(text);
    }
#else
    printf("package-check: the catalog sample: not run, the build reads no catalog (%s)\n", argv[2]);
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
    printf("package-check: the extension interface: not run, the build has no additional feature\n");
#endif

#if defined(WZ_FEATURE_SWITCH_DOORS) && WZ_FEATURE_SWITCH_DOORS == 1
    zext_link_set_t links = {0};
    const uint8_t named[] = {0, 32};
    CHECK(zext_link_set_from_slots(named, sizeof named, &links) == Z_OK &&
              links.slots == ((uint64_t)1 | ((uint64_t)1 << 32)),
          "the set of slots 0 and 32 is 0x%llx", (unsigned long long)links.slots);
    const uint8_t past[] = {64};
    CHECK(zext_link_set_from_slots(past, sizeof past, &links) != Z_OK &&
              links.slots == ((uint64_t)1 | ((uint64_t)1 << 32)),
          "slot 64 was taken, or the refusal wrote the set");
#else
    printf("package-check: the set of links: not run, the build has no link sets\n");
#endif

    printf("package-check: %d check(s), %d failure(s)\n", checks, failures);
    return failures == 0 ? 0 : 1;
}
