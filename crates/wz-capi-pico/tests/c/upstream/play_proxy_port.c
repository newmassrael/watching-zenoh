/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * Linked on a Unix beside the zenoh-pico programs that start `tests/utils/tcp_proxy.c`, with the
 * linker's `--wrap=tcp_proxy_create` (scripts/lib/pico_upstream_programs.py): the proxy dials the port
 * the program's session listens on, which the program hands it as a number and which play_addresses.c
 * replaced in the session's locator.
 */

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "play_addresses.h"
#include "utils/tcp_proxy.h"

tcp_proxy_t *__real_tcp_proxy_create(const char *listen_host, const char *target_host, uint16_t target_port);
tcp_proxy_t *__wrap_tcp_proxy_create(const char *listen_host, const char *target_host, uint16_t target_port);

tcp_proxy_t *__wrap_tcp_proxy_create(const char *listen_host, const char *target_host, uint16_t target_port) {
    char at[128];
    char *own;
    (void)snprintf(at, sizeof(at), "%s:%u", target_host != NULL ? target_host : "127.0.0.1", (unsigned)target_port);
    own = wz_play_own(at);
    if (own != NULL) {
        target_port = (uint16_t)strtoul(strrchr(own, ':') + 1, NULL, 10);
        free(own);
    }
    return __real_tcp_proxy_create(listen_host, target_host, target_port);
}
