// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the batch calls answer as a program opens, flushes and stops its window more than once, on
//! wz's pico ABI and on the real `libzenohpico.so`: the cell `zp_batch_start 0 scene-open-window`.

use std::path::Path;
use std::process::Command;

use wz_integration_tests::bounded::BoundedOutput as _;
use wz_integration_tests::common::{
    wz_capi_pico_cdylib, zenoh_pico_library_dir, zenoh_pico_shared_library, PortReservation,
};
use wz_integration_tests::two_libraries::lines_agree;

use super::pico_node_lists_twice_and_diff::compiled;

/// A peer that listens at `argv[1]` and a client that dials it, in one program. The client puts into
/// its window, starts it again before and after a flush, stops it, and starts it once more; each
/// call says what it answered, and the listener how many puts it was handed by then.
const PROGRAM: &str = r#"#include <stdio.h>
#include "zenoh-pico.h"

static z_owned_mutex_t lock;
static int heard;

static void on_sample(z_loaned_sample_t *sample, void *context) {
    (void)sample;
    (void)context;
    z_mutex_lock(z_loan_mut(lock));
    heard++;
    z_mutex_unlock(z_loan_mut(lock));
}

static int count(void) {
    z_mutex_lock(z_loan_mut(lock));
    int now = heard;
    z_mutex_unlock(z_loan_mut(lock));
    return now;
}

/* The puts handed over, once `want` are, or after ten seconds. */
static int counted(int want) {
    for (int i = 0; i < 1000 && count() < want; i++) z_sleep_ms(10);
    return count();
}

static z_result_t put(const z_loaned_session_t *session) {
    z_view_keyexpr_t key;
    z_view_keyexpr_from_str(&key, "wz/pico/window");
    z_owned_bytes_t payload;
    z_bytes_copy_from_str(&payload, "held");
    return z_put(session, z_loan(key), z_move(payload), NULL);
}

int main(int argc, char **argv) {
    if (argc < 2) { fprintf(stderr, "usage: program <endpoint>\n"); return 2; }
    z_mutex_init(&lock);
    z_owned_config_t config;
    z_config_default(&config);
    if (zp_config_insert(z_loan_mut(config), Z_CONFIG_MODE_KEY, "peer") < 0) return 1;
    if (zp_config_insert(z_loan_mut(config), Z_CONFIG_LISTEN_KEY, argv[1]) < 0) return 1;
    z_owned_session_t listener;
    z_result_t rc = z_open(&listener, z_move(config), NULL);
    if (rc < 0) { printf("listen=%d\n", (int)rc); return 1; }
    z_owned_closure_sample_t closure;
    z_closure(&closure, on_sample, NULL, NULL);
    z_view_keyexpr_t key;
    z_view_keyexpr_from_str(&key, "wz/pico/window");
    z_owned_subscriber_t subscriber;
    if (z_declare_subscriber(z_loan(listener), &subscriber, z_loan(key), z_move(closure), NULL) < 0) return 1;

    z_config_default(&config);
    if (zp_config_insert(z_loan_mut(config), Z_CONFIG_MODE_KEY, "client") < 0) return 1;
    if (zp_config_insert(z_loan_mut(config), Z_CONFIG_CONNECT_KEY, argv[1]) < 0) return 1;
    z_owned_session_t client;
    rc = z_open(&client, z_move(config), NULL);
    if (rc < 0) { printf("open=%d\n", (int)rc); return 1; }
    const z_loaned_session_t *session = z_loan(client);

    printf("closed.flush=%d\n", (int)zp_batch_flush(session));
    printf("closed.stop=%d\n", (int)zp_batch_stop(session));
    printf("start=%d\n", (int)zp_batch_start(session));
    printf("put=%d\n", (int)put(session));
    printf("open.start=%d\n", (int)zp_batch_start(session));
    printf("flush=%d\n", (int)zp_batch_flush(session));
    printf("heard=%d\n", counted(1));
    printf("flushed.start=%d\n", (int)zp_batch_start(session));
    printf("put=%d\n", (int)put(session));
    printf("stop=%d\n", (int)zp_batch_stop(session));
    printf("heard=%d\n", counted(2));
    printf("stopped.start=%d\n", (int)zp_batch_start(session));
    printf("stop=%d\n", (int)zp_batch_stop(session));

    z_drop(z_move(client));
    z_drop(z_move(subscriber));
    z_drop(z_move(listener));
    z_drop(z_move(lock));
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

/// A start on an open window answers `_Z_ERR_GENERIC` on both libraries and loses nothing the window
/// holds; a flush leaves the window open, and a stop alone lets a start open one again. The CONTROL
/// is the flush and the stop of a session with no window, and each start of a closed one, which
/// answer `Z_OK`. Turned red by either library answering a second start as taken, or by a flush that
/// closes the window.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "links the CMake-built libzenohpico.so oracle; run by run-ci Layer E, \
            whose ignored-test sweep carries no --skip token this file matches"]
fn a_start_on_an_open_window_is_refused_on_both_libraries() {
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
            "closed.flush=0",
            "closed.stop=0",
            "start=0",
            "put=0",
            "open.start=-128",
            "flush=0",
            "heard=1",
            "flushed.start=-128",
            "put=0",
            "stop=0",
            "heard=2",
            "stopped.start=0",
            "stop=0",
        ],
        "zenoh-pico's own answers"
    );
    lines_agree(&wz.lines().collect::<Vec<_>>(), &pico);
}
