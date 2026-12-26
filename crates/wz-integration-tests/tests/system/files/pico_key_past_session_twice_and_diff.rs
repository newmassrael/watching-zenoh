// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The key a publisher, a querier and an advanced publisher lend once their session was dropped, on
//! wz's pico ABI and on the real `libzenohpico.so`.
//!
//! zenoh-pico keeps the key in the entity (`vendor/zenoh-pico/include/zenoh-pico/net/publish.h` @
//! `_z_declared_keyexpr_t _key;`), and no header limits the loan to the session's life, so a program
//! may read it as long as it keeps the entity. The cells are `z_publisher_keyexpr 0
//! scene-session-dropped`, `z_querier_keyexpr 0 scene-session-dropped` and
//! `ze_advanced_publisher_keyexpr 0 scene-session-dropped`, the two libraries held to one answer.

use wz_integration_tests::common::{
    wz_capi_pico_cdylib, zenoh_pico_library_dir, zenoh_pico_shared_library,
};
use wz_integration_tests::two_libraries::lines_agree;

use super::pico_node_lists_twice_and_diff::{compiled, run};

/// One entity of each kind on a key of its own, the session dropped, and then what each lends: the
/// key, and the copy of a loan taken before the drop, read once the entity is gone too.
const PROBE: &str = r#"#include <stdio.h>
#include "zenoh-pico.h"

static void say(const char *what, const z_loaned_keyexpr_t *key) {
    z_view_string_t text;
    if (key == NULL || z_keyexpr_as_view_string(key, &text) < 0) {
        printf("%s=none\n", what);
        return;
    }
    printf("%s=%.*s\n", what, (int)z_string_len(z_loan(text)), z_string_data(z_loan(text)));
}

int main(int argc, char **argv) {
    if (argc < 3) { fprintf(stderr, "usage: probe <mode> <endpoint>\n"); return 2; }

    z_owned_config_t config;
    z_config_default(&config);
    if (zp_config_insert(z_loan_mut(config), Z_CONFIG_MODE_KEY, argv[1]) < 0) return 1;
    if (zp_config_insert(z_loan_mut(config), Z_CONFIG_CONNECT_KEY, argv[2]) < 0) return 1;
    z_owned_session_t session;
    z_result_t rc = z_open(&session, z_move(config), NULL);
    if (rc < 0) { printf("open=%d\n", (int)rc); return 1; }

    z_view_keyexpr_t key;
    z_owned_publisher_t publisher;
    z_view_keyexpr_from_str(&key, "demo/kept/publisher");
    if (z_declare_publisher(z_loan(session), &publisher, z_loan(key), NULL) < 0) return 1;
    z_owned_querier_t querier;
    z_view_keyexpr_from_str(&key, "demo/kept/querier");
    if (z_declare_querier(z_loan(session), &querier, z_loan(key), NULL) < 0) return 1;
    ze_owned_advanced_publisher_t advanced;
    z_view_keyexpr_from_str(&key, "demo/kept/advanced");
    if (ze_declare_advanced_publisher(z_loan(session), &advanced, z_loan(key), NULL) < 0) return 1;

    const z_loaned_keyexpr_t *before = z_publisher_keyexpr(z_loan(publisher));
    z_drop(z_move(session));

    say("publisher", z_publisher_keyexpr(z_loan(publisher)));
    say("querier", z_querier_keyexpr(z_loan(querier)));
    say("advanced", ze_advanced_publisher_keyexpr(z_loan(advanced)));
    z_owned_keyexpr_t copy;
    printf("copied=%d\n", (int)z_keyexpr_clone(&copy, before));
    z_drop(z_move(publisher));
    z_drop(z_move(querier));
    z_drop(z_move(advanced));
    say("copy", z_loan(copy));
    z_drop(z_move(copy));
    return 0;
}
"#;

/// What the program says on both libraries.
const KEYS: &str = "publisher=demo/kept/publisher\n\
                    querier=demo/kept/querier\n\
                    advanced=demo/kept/advanced\n\
                    copied=0\n\
                    copy=demo/kept/publisher\n";

/// Each entity kept past its session lends its key, and a copy of a loan taken while the session
/// stood is the key's text, on both libraries. Turned red by a loan that goes with the session.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "links the CMake-built libzenohpico.so oracle; run by run-ci Layer E, \
            whose ignored-test sweep carries no --skip token this file matches"]
fn an_entity_kept_past_its_session_lends_its_key_on_both_libraries() {
    // Through the registered resolver, not a path join: Layer A4 reads a test's foreign class off
    // the resolver functions its call graph names.
    let reference = zenoh_pico_shared_library();
    assert!(
        reference.is_file(),
        "the reference libzenohpico.so vanished between resolution and use"
    );
    let dir = tempfile::tempdir().expect("tempdir for the compiled probes");
    let cdylib = wz_capi_pico_cdylib();
    let wz_libdir = cdylib.parent().expect("cdylib has a parent");
    let pico_libdir = zenoh_pico_library_dir();
    let on_pico = compiled(dir.path(), &pico_libdir, "zenohpico", PROBE);
    let on_wz = compiled(dir.path(), wz_libdir, "wz_capi_pico", PROBE);
    for mode in ["client", "peer"] {
        let (pico, _) = run(&on_pico, &pico_libdir, mode);
        let (wz, _) = run(&on_wz, wz_libdir, mode);
        assert_eq!(pico, KEYS, "zenoh-pico as {mode}");
        lines_agree(
            &wz.lines().collect::<Vec<_>>(),
            &pico.lines().collect::<Vec<_>>(),
        );
    }
}
