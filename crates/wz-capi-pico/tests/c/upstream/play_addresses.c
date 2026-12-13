/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * Linked beside every zenoh-pico program scripts/lib/pico_upstream_programs.py runs, which compiles the
 * program with `zp_config_insert` and `z_config_default` defined as the two functions below: the
 * ports and the multicast groups the program's text fixes become the ones its play holds.
 *
 * zenoh-pico's programs name their addresses in their text (`tcp/127.0.0.1:7447`,
 * `udp/224.0.0.224:7447#iface=lo`) and find a router on zenoh's default scouting group, so two plays
 * on one host's network would meet. Every address of a program reaches its session through these two
 * calls of the public API. The runner states the play's own in WZ_PICO_PLAY_ADDRESSES, entries
 * `<the text's>><the play's>` joined by `|`, and each call replaces them in what it hands on; without the
 * variable the program's own addresses stand. The program's text is not changed, and one executable
 * serves every play and every host.
 */

#if defined(_MSC_VER) && !defined(_CRT_SECURE_NO_WARNINGS)
#define _CRT_SECURE_NO_WARNINGS
#endif

#undef zp_config_insert
#undef z_config_default

#include "play_addresses.h"

#include <ctype.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "zenoh-pico.h"

/* Writes `value` with the entries of `map` replaced to `out` (nowhere when NULL) and returns its
 * length. The first entry that matches at a place is taken and its replacement is not read again; an
 * entry matches a whole address, so `:7447` is not the start of `:74470`. */
static size_t wz_play_write(const char *map, const char *value, char *out, int *replaced) {
    size_t written = 0;
    while (*value != '\0') {
        const char *entry = map;
        const char *own = NULL;
        size_t named = 0;
        size_t own_len = 0;
        while (*entry != '\0' && own == NULL) {
            const char *mid = strchr(entry, '>');
            const char *end;
            size_t len;
            if (mid == NULL || mid == entry) {
                fprintf(stderr, "WZ_PICO_PLAY_ADDRESSES has an entry that names no address: %s\n", entry);
                abort();
            }
            end = strchr(mid, '|');
            if (end == NULL) {
                end = mid + strlen(mid);
            }
            len = (size_t)(mid - entry);
            if (strncmp(value, entry, len) == 0 && !isalnum((unsigned char)value[len])) {
                own = mid + 1;
                own_len = (size_t)(end - own);
                named = len;
            }
            entry = *end == '|' ? end + 1 : end;
        }
        if (own != NULL) {
            if (out != NULL) {
                memcpy(out + written, own, own_len);
            }
            written += own_len;
            value += named;
            *replaced = 1;
        } else {
            if (out != NULL) {
                out[written] = *value;
            }
            written += 1;
            value += 1;
        }
    }
    return written;
}

char *wz_play_own(const char *value) {
    const char *map = getenv("WZ_PICO_PLAY_ADDRESSES");
    int replaced = 0;
    size_t len;
    char *own;
    if (map == NULL || value == NULL) {
        return NULL;
    }
    len = wz_play_write(map, value, NULL, &replaced);
    if (!replaced) {
        return NULL;
    }
    own = (char *)malloc(len + 1);
    if (own == NULL) {
        fprintf(stderr, "no memory for an address of the play\n");
        abort();
    }
    (void)wz_play_write(map, value, own, &replaced);
    own[len] = '\0';
    return own;
}

#ifdef __cplusplus
extern "C" {
#endif

z_result_t wz_play_config_insert(z_loaned_config_t *config, uint8_t key, const char *value);
z_result_t wz_play_config_default(z_owned_config_t *config);

z_result_t wz_play_config_insert(z_loaned_config_t *config, uint8_t key, const char *value) {
    char *own = wz_play_own(value);
    z_result_t said;
    if (own == NULL) {
        return zp_config_insert(config, key, value);
    }
    said = zp_config_insert(config, key, own);
    free(own);
    return said;
}

/* The scouting group a default config holds, or the header's default where the library answers none,
 * is replaced as any address is, so a library whose default is another group still scouts there and
 * finds no router. */
z_result_t wz_play_config_default(z_owned_config_t *config) {
    z_result_t said = z_config_default(config);
    const char *group;
    char *own;
    if (said != 0) {
        return said;
    }
    group = zp_config_get(z_config_loan(config), Z_CONFIG_MULTICAST_LOCATOR_KEY);
    own = wz_play_own(group != NULL ? group : Z_CONFIG_MULTICAST_LOCATOR_DEFAULT);
    if (own != NULL) {
        said = zp_config_insert(z_config_loan_mut(config), Z_CONFIG_MULTICAST_LOCATOR_KEY, own);
        free(own);
    }
    return said;
}

#ifdef __cplusplus
}
#endif
