/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * A program built on the header scripts/lib/wz_node.py writes for a node from the library this
 * program links: `--emit-c crates/wz-capi-pico/tests/c/pico-node.toml --library <it>`, the plan
 * asked of that library loaded through ctypes (scripts/pico-c-program.sh, WZ_PICO_NODE).
 * Compiled, the header's assertions hold the node to this build's config.h. Run, the program
 * makes the config the header states over the header's storage, asks the library for its plan
 * and holds every size of the header to it: a header written from another library, or by a
 * reading of the plan's struct that differs from the library's, fails here.
 *
 * The library needs config-plan and object-pool-region.
 *
 * expect-line: pico-node-header: the header is the library's plan
 */

#include <stdint.h>
#include <stdio.h>
#include <string.h>

#define WZ_NODE_PICO_NODE_DEFINE
#include "wz_node.h"

_Static_assert(WZ_NODE_PICO_NODE_CONNECT_COUNT == 1, "the declaration dials one router");

static int checks = 0;
static int failures = 0;

static void check(int held, const char *what) {
    checks++;
    if (!held) {
        failures++;
        printf("pico-node-header: FAIL: %s\n", what);
    }
}

static void check_size(const char *what, size_t stated, size_t planned) {
    checks++;
    if (stated != planned) {
        failures++;
        printf("pico-node-header: FAIL: %s: the header states %zu, the library plans %zu\n", what, stated,
               planned);
    }
}

int main(void) {
    z_owned_config_t config;
    if (z_config_default(&config) != Z_OK) {
        printf("pico-node-header: FAIL: no config\n");
        return 1;
    }
    z_loaned_config_t *lent = z_config_loan_mut(&config);
    check(zp_config_insert(lent, Z_CONFIG_MODE_KEY, WZ_NODE_PICO_NODE_MODE) == Z_OK,
          "the header's mode is inserted");
    check(zp_config_insert(lent, Z_CONFIG_CONNECT_KEY, WZ_NODE_PICO_NODE_CONNECT_0) == Z_OK,
          "the header's router is inserted");
#ifdef WZ_NODE_PICO_NODE_LISTEN
    check(zp_config_insert(lent, Z_CONFIG_LISTEN_KEY, WZ_NODE_PICO_NODE_LISTEN) == Z_OK,
          "the header's listen locator is inserted");
#endif
#ifdef WZ_NODE_PICO_NODE_DOCUMENT
    check(zext_config_apply_document(lent, WZ_NODE_PICO_NODE_DOCUMENT) == Z_OK,
          "the header's document is read");
#endif
#ifdef WZ_NODE_PICO_NODE_LINK_COUNT
    {
        static const char *const endpoints[WZ_NODE_PICO_NODE_LINK_COUNT] = WZ_NODE_PICO_NODE_LINK_ENDPOINTS;
        static const zext_link_settings_t settings[WZ_NODE_PICO_NODE_LINK_COUNT] = WZ_NODE_PICO_NODE_LINK_SETTINGS;
        for (size_t at = 0; at < WZ_NODE_PICO_NODE_LINK_COUNT; at++) {
            check(zext_config_set_link_settings(lent, endpoints[at], &settings[at]) == Z_OK,
                  "the header's settings of a link are stated");
        }
    }
#endif
    check(zext_config_set_session_region(lent, wz_node_pico_node_session_region,
                                         sizeof wz_node_pico_node_session_region) == Z_OK,
          "the header's storage of the session is named");

    zext_config_plan_t plan;
    memset(&plan, 0, sizeof plan);
    plan.struct_size = sizeof plan;
    z_result_t planned = zext_config_get_plan(z_config_loan(&config), &plan);
    z_config_drop(z_config_move(&config));
    if (planned != Z_OK) {
        printf("pico-node-header: FAIL: the library answered %d to the plan of the header's config\n",
               (int)planned);
        return 1;
    }

    check_size("the violations", 0, plan.violations);
    check_size("the session's bytes", WZ_NODE_PICO_NODE_SESSION_BYTES, plan.session_bytes);
    check_size("the region's bytes", WZ_NODE_PICO_NODE_SESSION_REGION_BYTES, plan.region_bytes);
    check_size("the region's alignment", WZ_NODE_PICO_NODE_SESSION_ALIGN, plan.region_align);
    check_size("the pools' bytes", WZ_NODE_PICO_NODE_OBJECT_POOL_BYTES, plan.object_pool_bytes);
    check((uintptr_t)wz_node_pico_node_session_region % plan.region_align == 0,
          "the session's storage is on its alignment");

    printf("pico-node-header: %d checks, %d failed\n", checks, failures);
    if (failures != 0) {
        return 1;
    }
    printf("pico-node-header: the header is the library's plan\n");
    return 0;
}
