// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the Request of a get tells the peer of the target the program asked for, on wz's pico ABI
//! and on the real `libzenohpico.so`.
//!
//! One program opens a client session to a peer and asks one get at the target it is given. The
//! peer is this test, which reads the Request off the link. A get that states no other target than
//! the default says none on both libraries. The other two are the cell `Z_QUERY_TARGET_ALL 0 scene`
//! and the cell `Z_QUERY_TARGET_ALL_COMPLETE 0 scene`, each library held to its own: the nodes that
//! route and answer the get read its target nowhere else.

use wz_integration_tests::common::{
    wz_capi_pico_cdylib, zenoh_pico_library_dir, zenoh_pico_shared_library,
};
use wz_integration_tests::two_libraries::{each_its_own, Answer, JudgedCell};

use super::pico_node_lists_twice_and_diff::{compiled, run};

/// The key of the get, which its Request writes out whole.
const KEY: &str = "wz/pico/query/target";

/// One get on [`KEY`] at the target the command line names, of a client of the endpoint it gives.
const PROBE: &str = r#"#include <stdio.h>
#include <string.h>
#include "zenoh-pico.h"

static void ignore(z_loaned_reply_t *reply, void *context) {
    (void)reply;
    (void)context;
}

int main(int argc, char **argv) {
    if (argc < 3) { fprintf(stderr, "usage: probe <target> <endpoint>\n"); return 2; }

    z_get_options_t options;
    z_get_options_default(&options);
    if (strcmp(argv[1], "best-matching") == 0) { options.target = Z_QUERY_TARGET_BEST_MATCHING; }
    else if (strcmp(argv[1], "all") == 0) { options.target = Z_QUERY_TARGET_ALL; }
    else if (strcmp(argv[1], "all-complete") == 0) { options.target = Z_QUERY_TARGET_ALL_COMPLETE; }
    else { return 2; }

    z_owned_config_t config;
    z_config_default(&config);
    if (zp_config_insert(z_loan_mut(config), Z_CONFIG_MODE_KEY, "client") < 0) return 1;
    if (zp_config_insert(z_loan_mut(config), Z_CONFIG_CONNECT_KEY, argv[2]) < 0) return 1;
    z_owned_session_t session;
    z_result_t rc = z_open(&session, z_move(config), NULL);
    if (rc < 0) { printf("open=%d\n", (int)rc); return 1; }

    z_view_keyexpr_t key;
    if (z_view_keyexpr_from_str(&key, "wz/pico/query/target") < 0) return 1;
    z_owned_closure_reply_t closure;
    z_closure_reply(&closure, ignore, NULL, NULL);
    rc = z_get(z_loan(session), z_loan(key), "", z_move(closure), &options);
    printf("get=%d\n", (int)rc);
    z_drop(z_move(session));
    return rc < 0;
}
"#;

/// The ids of a Request's extensions of the target and of the timeout, the target's marked as one
/// a peer may not skip.
const TARGET: u8 = 0x14;
const TIMEOUT: u8 = 0x06;

/// The target the Request of the get on [`KEY`] states in `said`, `None` where it states none. The
/// Request's extensions lie behind its key, each a header and an integer; both libraries state
/// the get's timeout, so there is always one.
fn target_told(said: &[u8]) -> Option<u64> {
    let at = said
        .windows(KEY.len())
        .position(|bytes| bytes == KEY.as_bytes())
        .expect("the Request of the get reached the peer");
    let mut rest = said[at + KEY.len()..].iter().copied();
    let (mut target, mut timed) = (None, false);
    loop {
        let header = rest.next().expect("a header of an extension");
        assert_eq!(header & 0x60, 0x20, "an extension of one integer");
        let mut value = 0;
        for shift in (0..).step_by(7) {
            let byte = rest.next().expect("a byte of the integer");
            value |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                break;
            }
        }
        match header & 0x1f {
            TARGET => target = Some(value),
            TIMEOUT => timed = true,
            _ => {}
        }
        if header & 0x80 == 0 {
            break;
        }
    }
    assert!(timed, "the extensions read are the Request's");
    target
}

/// A get of all, or of the complete ones, tells the peer so on wz, whose peers and routers then
/// answer it as zenoh-pico's header promises, and tells it nothing on zenoh-pico, whose body writes
/// the default target into every Request. A get of the default says nothing on both. Turned red by
/// either library writing another target.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "links the CMake-built libzenohpico.so oracle; run by run-ci Layer E, \
            whose ignored-test sweep carries no --skip token this file matches"]
fn a_gets_target_reaches_the_peer_as_each_library_writes_it() {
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
    let on_wz = compiled(dir.path(), wz_libdir, "wz_capi_pico", PROBE);
    let on_pico = compiled(dir.path(), &pico_libdir, "zenohpico", PROBE);

    let pico_told = |target| target_told(&run(&on_pico, &pico_libdir, target).1);
    let wz_told = |target| target_told(&run(&on_wz, wz_libdir, target).1);

    assert_eq!(pico_told("best-matching"), None);
    assert_eq!(wz_told("best-matching"), None);
    for (cell, target, told_on_wz) in [
        (
            JudgedCell::named("Z_QUERY_TARGET_ALL 0 scene"),
            "all",
            Some(1),
        ),
        (
            JudgedCell::named("Z_QUERY_TARGET_ALL_COMPLETE 0 scene"),
            "all-complete",
            Some(2),
        ),
    ] {
        each_its_own(
            &[cell],
            Answer {
                said: pico_told(target),
                own: None,
            },
            Answer {
                said: wz_told(target),
                own: told_on_wz,
            },
        );
    }
}
