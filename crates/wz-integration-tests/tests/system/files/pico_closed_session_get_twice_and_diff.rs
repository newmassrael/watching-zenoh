// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a get and a liveliness get of a session its program closed answer, and how often each
//! closure is dropped, on wz's pico ABI and on the real `libzenohpico.so`: the cell
//! `z_get 0 scene-closed-session` and the cell `z_liveliness_get 0 scene-closed-session`.

use std::path::Path;
use std::process::Command;

use wz_integration_tests::bounded::BoundedOutput as _;
use wz_integration_tests::common::{
    wz_capi_pico_cdylib, zenoh_pico_library_dir, zenoh_pico_shared_library, PortReservation,
};
use wz_integration_tests::two_libraries::lines_agree;

use super::pico_node_lists_twice_and_diff::compiled;

/// A peer that listens at `argv[1]`, gets while it is open, closes its session and gets again. Each
/// get says what it answered and how often its closure was dropped by the time the call returned.
const PROGRAM: &str = r#"#include <stdio.h>
#include "zenoh-pico.h"

static void on_reply(z_loaned_reply_t *reply, void *context) {
    (void)reply;
    (void)context;
    printf("replied\n");
}

static void on_drop(void *context) { *(int *)context += 1; }

static int dropped[3];

static z_result_t get(const z_loaned_session_t *session, const z_loaned_keyexpr_t *key, int at) {
    z_owned_closure_reply_t closure;
    z_closure_reply(&closure, on_reply, on_drop, &dropped[at]);
    return z_get(session, key, "", z_move(closure), NULL);
}

int main(int argc, char **argv) {
    if (argc < 2) { fprintf(stderr, "usage: program <endpoint>\n"); return 2; }
    z_owned_config_t config;
    z_config_default(&config);
    if (zp_config_insert(z_loan_mut(config), Z_CONFIG_MODE_KEY, "peer") < 0) return 1;
    if (zp_config_insert(z_loan_mut(config), Z_CONFIG_LISTEN_KEY, argv[1]) < 0) return 1;
    z_owned_session_t session;
    z_result_t rc = z_open(&session, z_move(config), NULL);
    if (rc < 0) { printf("open=%d\n", (int)rc); return 1; }
    z_view_keyexpr_t key;
    z_view_keyexpr_from_str(&key, "wz/pico/closed");

    rc = get(z_loan(session), z_loan(key), 0);
    printf("open.get=%d dropped=%d\n", (int)rc, dropped[0]);
    printf("close=%d\n", (int)z_close(z_loan_mut(session), NULL));

    rc = get(z_loan(session), z_loan(key), 1);
    printf("closed.get=%d dropped=%d\n", (int)rc, dropped[1]);
    z_owned_closure_reply_t closure;
    z_closure_reply(&closure, on_reply, on_drop, &dropped[2]);
    rc = z_liveliness_get(z_loan(session), z_loan(key), z_move(closure), NULL);
    printf("closed.liveliness_get=%d dropped=%d\n", (int)rc, dropped[2]);

    z_drop(z_move(session));
    printf("end dropped=%d,%d,%d\n", dropped[0], dropped[1], dropped[2]);
    return 0;
}
"#;

/// What [`PROGRAM`] prints on the library `name` of `libdir`.
fn said(dir: &Path, libdir: &Path, name: &str) -> String {
    let program = compiled(dir, libdir, name, PROGRAM);
    let port = PortReservation::pick();
    let out = Command::new(&program)
        .arg(format!("tcp/127.0.0.1:{}", port.port()))
        .env("LD_LIBRARY_PATH", libdir)
        .output_bounded()
        .unwrap_or_else(|why| panic!("spawn {}: {why}", program.display()));
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        out.status.success(),
        "the program on {name} did not reach its end ({}):\n{text}",
        out.status
    );
    text
}

/// A get and a liveliness get of a session its program closed answer `_Z_ERR_SESSION_CLOSED` and
/// drop their closures once, inside the call, on both libraries. The CONTROL is the get before the
/// close, of a peer nobody dialled, which answers `Z_OK`. Turned red by either library answering a
/// closed session's get as one that reached nobody, or by a closure dropped twice or never.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "links the CMake-built libzenohpico.so oracle; run by run-ci Layer E, \
            whose ignored-test sweep carries no --skip token this file matches"]
fn a_get_of_a_closed_session_says_so_on_both_libraries() {
    // Through the registered resolver, not a path join: Layer A4 reads a test's foreign class off
    // the resolver functions its call graph names.
    let reference = zenoh_pico_shared_library();
    assert!(
        reference.is_file(),
        "the reference libzenohpico.so vanished between resolution and use"
    );
    let dir = tempfile::tempdir().expect("tempdir for the compiled programs");
    let cdylib = wz_capi_pico_cdylib();
    let wz_libdir = cdylib.parent().expect("cdylib has a parent");
    let pico = said(dir.path(), &zenoh_pico_library_dir(), "zenohpico");
    let wz = said(dir.path(), wz_libdir, "wz_capi_pico");
    let pico: Vec<&str> = pico.lines().collect();
    assert_eq!(
        pico,
        [
            "open.get=0 dropped=1",
            "close=0",
            "closed.get=-73 dropped=1",
            "closed.liveliness_get=-73 dropped=1",
            "end dropped=1,1,1",
        ],
        "zenoh-pico's own answers"
    );
    lines_agree(&wz.lines().collect::<Vec<_>>(), &pico);
}
