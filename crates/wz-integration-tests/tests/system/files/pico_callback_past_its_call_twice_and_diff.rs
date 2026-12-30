// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What outlasts a call into the program, on wz's pico ABI and on the real `libzenohpico.so`: a
//! query the program keeps past the callback it was handed to, the cell
//! `z_query_drop 0 scene-held-past-its-callback`, and a callback that runs as another thread closes
//! its session and goes on until that session reads closed, the cells
//! `z_close 0 scene-callback-running` and `z_session_is_closed 0 scene-asked-while-the-close-waits`.

use std::path::Path;
use std::process::Command;

use wz_integration_tests::bounded::BoundedOutput as _;
use wz_integration_tests::common::{
    wz_capi_pico_cdylib, zenoh_pico_library_dir, zenoh_pico_shared_library, PortReservation,
};
use wz_integration_tests::two_libraries::lines_agree;

use super::pico_node_lists_twice_and_diff::compiled;

/// A peer that listens at `argv[1]` with a queryable and a peer that dials it and asks, each of its
/// three gets answered by a callback of the listener's read task that does one thing: keep the query,
/// answer it, or go on until the listener's session reads closed.
///
/// Every wait is for a state another thread writes under one lock, and none has a deadline of the
/// program's: a library that never writes it is ended by the bound on the program's run. That the
/// kept query's end was not sent is read once a later get over the same link has ended, whose end
/// was sent after it.
const PROGRAM: &str = r#"#include <stdio.h>
#include "zenoh-pico.h"

enum { KEEPS, ANSWERS, AWAITS_THE_CLOSE };

static z_owned_mutex_t lock;
static z_owned_condvar_t changed;
static int task;
static int kept, entered, returned, dropped;
static int replies[3], ended[3];
static z_owned_query_t held;
static z_owned_session_t listener;

static void raise_word(int *word) {
    z_mutex_lock(z_loan_mut(lock));
    *word += 1;
    z_condvar_signal(z_loan_mut(changed));
    z_mutex_unlock(z_loan_mut(lock));
}

static int read_word(const int *word) {
    z_mutex_lock(z_loan_mut(lock));
    int value = *word;
    z_mutex_unlock(z_loan_mut(lock));
    return value;
}

static void await_word(const int *word) {
    z_mutex_lock(z_loan_mut(lock));
    while (*word == 0) { z_condvar_wait(z_loan_mut(changed), z_loan_mut(lock)); }
    z_mutex_unlock(z_loan_mut(lock));
}

static z_result_t answer(const z_loaned_query_t *query) {
    z_owned_bytes_t body;
    z_bytes_copy_from_str(&body, "answer");
    return z_query_reply(query, z_query_keyexpr(query), z_move(body), NULL);
}

static void on_query(z_loaned_query_t *query, void *context) {
    (void)context;
    switch (read_word(&task)) {
        case KEEPS:
            if (z_query_clone(&held, query) == Z_OK) { raise_word(&kept); }
            break;
        case ANSWERS:
            answer(query);
            break;
        default:
            raise_word(&entered);
            while (!z_session_is_closed(z_loan(listener))) {}
            raise_word(&returned);
    }
}

static void on_queryable_drop(void *context) { raise_word((int *)context); }

static void on_reply(z_loaned_reply_t *reply, void *context) {
    if (z_reply_is_ok(reply)) { raise_word(&replies[(int *)context - ended]); }
}

static void on_get_end(void *context) { raise_word((int *)context); }

static z_result_t open_peer(z_owned_session_t *out, uint8_t key, const char *endpoint) {
    z_owned_config_t config;
    z_config_default(&config);
    if (zp_config_insert(z_loan_mut(config), Z_CONFIG_MODE_KEY, "peer") < 0) return -1;
    if (zp_config_insert(z_loan_mut(config), key, endpoint) < 0) return -1;
    return z_open(out, z_move(config), NULL);
}

/* A get the callback of the listener does `what` with. */
static z_result_t ask(const z_loaned_session_t *session, const z_loaned_keyexpr_t *key, int what) {
    z_mutex_lock(z_loan_mut(lock));
    task = what;
    z_mutex_unlock(z_loan_mut(lock));
    z_owned_closure_reply_t closure;
    z_closure_reply(&closure, on_reply, on_get_end, &ended[what]);
    z_get_options_t options;
    z_get_options_default(&options);
    options.timeout_ms = 3600000;
    return z_get(session, key, "", z_move(closure), &options);
}

int main(int argc, char **argv) {
    if (argc < 2) { fprintf(stderr, "usage: program <endpoint>\n"); return 2; }
    z_mutex_init(&lock);
    z_condvar_init(&changed);
    z_view_keyexpr_t key;
    z_view_keyexpr_from_str(&key, "wz/pico/past-its-call");

    z_result_t rc = open_peer(&listener, Z_CONFIG_LISTEN_KEY, argv[1]);
    if (rc < 0) { printf("listener=%d\n", (int)rc); return 1; }
    z_owned_closure_query_t closure;
    z_closure_query(&closure, on_query, on_queryable_drop, &dropped);
    rc = z_declare_background_queryable(z_loan(listener), z_loan(key), z_move(closure), NULL);
    if (rc < 0) { printf("queryable=%d\n", (int)rc); return 1; }
    z_owned_session_t dialler;
    rc = open_peer(&dialler, Z_CONFIG_CONNECT_KEY, argv[1]);
    if (rc < 0) { printf("dialler=%d\n", (int)rc); return 1; }

    printf("kept.get=%d\n", (int)ask(z_loan(dialler), z_loan(key), KEEPS));
    await_word(&kept);
    printf("answered.get=%d\n", (int)ask(z_loan(dialler), z_loan(key), ANSWERS));
    await_word(&ended[ANSWERS]);
    printf("answered replies=%d\n", read_word(&replies[ANSWERS]));
    printf("while kept ended=%d\n", read_word(&ended[KEEPS]));
    printf("kept.reply=%d\n", (int)answer(z_loan(held)));
    z_drop(z_move(held));
    await_word(&ended[KEEPS]);
    printf("let go of replies=%d ended=%d\n", read_word(&replies[KEEPS]), read_word(&ended[KEEPS]));

    printf("awaiting.get=%d\n", (int)ask(z_loan(dialler), z_loan(key), AWAITS_THE_CLOSE));
    await_word(&entered);
    printf("before the close closed=%d\n", (int)z_session_is_closed(z_loan(listener)));
    rc = z_close(z_loan_mut(listener), NULL);
    printf("close=%d returned=%d dropped=%d\n", (int)rc, read_word(&returned), read_word(&dropped));
    printf("after the close closed=%d\n", (int)z_session_is_closed(z_loan(listener)));

    z_drop(z_move(listener));
    z_drop(z_move(dialler));
    printf("end ended=%d,%d,%d dropped=%d\n", ended[0], ended[1], ended[2], dropped);
    z_drop(z_move(changed));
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
        .unwrap_or_else(|why| panic!("run {}: {why}", program.display()));
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        out.status.success(),
        "the program on {name} did not reach its end ({}):\n{text}",
        out.status
    );
    text
}

/// On both libraries a query kept past its callback is answered after it, and its get ends when the
/// program lets go of it and not before; and a close made as a callback runs reads the session closed
/// to that callback, waits for it, and returns with the callback's context dropped. Turned red by a
/// query's end sent as its callback returns; by a session that reads closed only once its close has
/// waited, where the callback and the close wait for each other and the program is ended at its bound;
/// and by a close that returns before the callback does.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "links the CMake-built libzenohpico.so oracle; run by run-ci Layer E, \
            whose ignored-test sweep carries no --skip token this file matches"]
fn a_kept_query_and_a_running_callback_outlast_their_calls_alike_on_both_libraries() {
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
            "kept.get=0",
            "answered.get=0",
            "answered replies=1",
            "while kept ended=0",
            "kept.reply=0",
            "let go of replies=1 ended=1",
            "awaiting.get=0",
            "before the close closed=0",
            "close=0 returned=1 dropped=1",
            "after the close closed=1",
            "end ended=1,1,1 dropped=1",
        ],
        "zenoh-pico's own answers"
    );
    lines_agree(&wz.lines().collect::<Vec<_>>(), &pico);
}
