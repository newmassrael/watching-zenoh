// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A publisher whose peer declares its one subscriber again, under the same id and on another key, on
//! wz's pico ABI and on the real `libzenohpico.so`: the cell
//! `z_publisher_get_matching_status 0 scene-redeclared-id`.
//!
//! The test is the peer the program dials. It puts a sample behind the second declaration, so the
//! program asks once that declaration is read.

use std::net::TcpListener;
use std::path::Path;
use std::process::{Command, Stdio};

use wz_integration_tests::common::{
    wz_capi_pico_cdylib, zenoh_pico_library_dir, zenoh_pico_shared_library, ChildGuard,
};
use wz_integration_tests::two_libraries::{each_its_own, Answer, JudgedCell};
use wz_session_wire_fixtures::craft_frame_wire;

use super::one_dialled_peer::{send, session_of};
use super::pico_missing_fragment_twice_and_diff::which;
use super::pico_node_lists_twice_and_diff::compiled;

/// A client that says over its link that its publisher matches a subscriber, and then, once it was
/// handed a sample, whether the publisher still does.
const PROBE: &str = r#"#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include "zenoh-pico.h"

static atomic_int heard;

static void on_sample(z_loaned_sample_t *sample, void *context) {
    (void)sample;
    (void)context;
    atomic_store(&heard, 1);
}

static void say(const z_loaned_session_t *session, const char *word) {
    z_view_keyexpr_t key;
    z_view_keyexpr_from_str(&key, "says");
    z_owned_bytes_t payload;
    z_bytes_copy_from_str(&payload, word);
    z_put(session, z_loan(key), z_move(payload), NULL);
}

static bool matches(const z_loaned_publisher_t *publisher) {
    z_matching_status_t status;
    if (z_publisher_get_matching_status(publisher, &status) < 0) exit(1);
    return status.matching;
}

int main(int argc, char **argv) {
    if (argc < 2) { fprintf(stderr, "usage: probe <endpoint>\n"); return 2; }

    z_owned_config_t config;
    z_config_default(&config);
    if (zp_config_insert(z_loan_mut(config), Z_CONFIG_MODE_KEY, "client") < 0) return 1;
    if (zp_config_insert(z_loan_mut(config), Z_CONFIG_CONNECT_KEY, argv[1]) < 0) return 1;
    z_owned_session_t session;
    if (z_open(&session, z_move(config), NULL) < 0) return 1;
    z_view_keyexpr_t behind;
    z_view_keyexpr_from_str(&behind, "behind");
    z_owned_closure_sample_t callback;
    z_closure_sample(&callback, on_sample, NULL, NULL);
    z_owned_subscriber_t subscriber;
    if (z_declare_subscriber(z_loan(session), &subscriber, z_loan(behind), z_move(callback), NULL) < 0) return 1;
    z_view_keyexpr_t key;
    z_view_keyexpr_from_str(&key, "a/b");
    z_owned_publisher_t publisher;
    if (z_declare_publisher(z_loan(session), &publisher, z_loan(key), NULL) < 0) return 1;

    say(z_loan(session), "declared");
    while (!matches(z_loan(publisher))) z_sleep_ms(1);
    say(z_loan(session), "matched");
    while (atomic_load(&heard) == 0) z_sleep_ms(1);
    say(z_loan(session), matches(z_loan(publisher)) ? "still" : "no more");
    getchar();
    return 0;
}
"#;

/// The peer's subscriber of id 7, declared on the publisher's key and then on another.
const DECLARED: &[u8] = b"\x1E\x22\x07\x00\x03a/b";
const DECLARED_AGAIN: &[u8] = b"\x1E\x22\x07\x00\x03c/d";

/// A put on the key the program subscribes to.
const BEHIND: &[u8] = b"\x3D\x00\x06behind\x01\x04next";

/// Whether the publisher of the program on the library in `libdir` matches a subscriber once the
/// peer's names another key.
fn answer(dir: &Path, libdir: &Path, name: &str) -> &'static str {
    let program = compiled(dir, libdir, name, PROBE);
    let listener = TcpListener::bind("127.0.0.1:0").expect("a listener of the kernel's port");
    let address = listener.local_addr().expect("the port the kernel chose");
    let child = Command::new(&program)
        .arg(format!("tcp/{address}"))
        .env("LD_LIBRARY_PATH", libdir)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap_or_else(|why| panic!("{} did not run: {why}", program.display()));
    let mut program = ChildGuard::wrap("the publisher's program", child);
    let mut link = session_of(program.child_mut(), &listener)
        .unwrap_or_else(|status| panic!("the program ended ({status}) and never dialled"));

    which(&mut link, &[b"declared"]);
    send(&mut link, &[&craft_frame_wire(0, true), DECLARED].concat());
    which(&mut link, &[b"matched"]);
    send(
        &mut link,
        &[&craft_frame_wire(1, true), DECLARED_AGAIN, BEHIND].concat(),
    );
    match which(&mut link, &[b"still", b"no more"]) {
        b"still" => "matches",
        _ => "matches none",
    }
}

/// An id declared again names its new key alone on wz, as on zenoh, so a publisher on the key it
/// named before matches no subscriber; zenoh-pico keeps the first key. Turned red by a wz that keeps
/// the key an id named first.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "links the CMake-built libzenohpico.so oracle; run by run-ci Layer E, \
            whose ignored-test sweep carries no --skip token this file matches"]
fn an_id_declared_again_leaves_its_first_key_on_wz() {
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
    each_its_own(
        &[JudgedCell::named(
            "z_publisher_get_matching_status 0 scene-redeclared-id",
        )],
        Answer {
            said: answer(dir.path(), &zenoh_pico_library_dir(), "zenohpico"),
            own: "matches",
        },
        Answer {
            said: answer(dir.path(), wz_libdir, "wz_capi_pico"),
            own: "matches none",
        },
    );
}
