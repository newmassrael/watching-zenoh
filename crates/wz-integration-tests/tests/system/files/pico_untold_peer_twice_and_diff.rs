// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A publisher's first put and a querier's first get to a peer that has not said what it holds, on
//! wz's pico ABI and on the real `libzenohpico.so`: the cells
//! `z_publisher_put 0 scene-untold-peer` and `z_querier_get 0 scene-untold-peer`.
//!
//! The test is the peer the program dials: it answers no Interest, so a match of its may still be on
//! its way. The program puts a word of the session's own behind the one asked about, on a key no filter
//! judges, so the first of the two the peer reads says whether the other was sent.

use std::net::TcpListener;
use std::path::Path;
use std::process::{Command, Stdio};

use wz_integration_tests::common::{
    wz_capi_pico_cdylib, zenoh_pico_library_dir, zenoh_pico_shared_library, ChildGuard,
};
use wz_integration_tests::two_libraries::{each_its_own, Answer, JudgedCell};

use super::one_dialled_peer::session_of;
use super::pico_missing_fragment_twice_and_diff::which;
use super::pico_node_lists_twice_and_diff::compiled;

/// A client that declares a publisher or a querier, as its second argument says, uses it at once, and
/// then puts a word of the session's own. A call that does not answer `Z_OK` ends it.
const PROBE: &str = r#"#include <stdio.h>
#include <string.h>
#include "zenoh-pico.h"

static void on_reply(z_loaned_reply_t *reply, void *context) {
    (void)reply;
    (void)context;
}

int main(int argc, char **argv) {
    if (argc < 3) { fprintf(stderr, "usage: probe <endpoint> put|get\n"); return 2; }

    z_owned_config_t config;
    z_config_default(&config);
    if (zp_config_insert(z_loan_mut(config), Z_CONFIG_MODE_KEY, "client") < 0) return 1;
    if (zp_config_insert(z_loan_mut(config), Z_CONFIG_CONNECT_KEY, argv[1]) < 0) return 1;
    z_owned_session_t session;
    if (z_open(&session, z_move(config), NULL) < 0) return 1;
    z_view_keyexpr_t key;
    z_view_keyexpr_from_str(&key, "a/b");

    z_owned_publisher_t publisher;
    z_owned_querier_t querier;
    if (strcmp(argv[2], "put") == 0) {
        if (z_declare_publisher(z_loan(session), &publisher, z_loan(key), NULL) < 0) return 1;
        z_owned_bytes_t payload;
        z_bytes_copy_from_str(&payload, "at once");
        if (z_publisher_put(z_loan(publisher), z_move(payload), NULL) != Z_OK) return 1;
    } else {
        if (z_declare_querier(z_loan(session), &querier, z_loan(key), NULL) < 0) return 1;
        z_owned_closure_reply_t callback;
        z_closure_reply(&callback, on_reply, NULL, NULL);
        if (z_querier_get(z_loan(querier), "at once", z_move(callback), NULL) != Z_OK) return 1;
    }

    z_view_keyexpr_t behind;
    z_view_keyexpr_from_str(&behind, "says");
    z_owned_bytes_t payload;
    z_bytes_copy_from_str(&payload, "behind");
    if (z_put(z_loan(session), z_loan(behind), z_move(payload), NULL) != Z_OK) return 1;
    getchar();
    return 0;
}
"#;

/// Whether the peer was sent what the program on the library in `libdir` did at once with the entity
/// `does` names.
fn answer(dir: &Path, libdir: &Path, name: &str, does: &str) -> &'static str {
    let program = compiled(dir, libdir, name, PROBE);
    let listener = TcpListener::bind("127.0.0.1:0").expect("a listener of the kernel's port");
    let address = listener.local_addr().expect("the port the kernel chose");
    let child = Command::new(&program)
        .args([&format!("tcp/{address}"), does])
        .env("LD_LIBRARY_PATH", libdir)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap_or_else(|why| panic!("{} did not run: {why}", program.display()));
    let mut program = ChildGuard::wrap("the program of a peer that says nothing", child);
    let mut link = session_of(program.child_mut(), &listener)
        .unwrap_or_else(|status| panic!("the program ended ({status}) and never dialled"));
    match which(&mut link, &[b"at once", b"behind"]) {
        b"at once" => "sent",
        _ => "answered as sent, and not sent",
    }
}

/// What a program does at once with a publisher or a querier it declared reaches a peer that has not
/// said what it holds on wz alone: zenoh-pico holds both back and answers each `Z_OK`. Turned red by a
/// wz filter that holds back what a peer may still declare a match for.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "links the CMake-built libzenohpico.so oracle; run by run-ci Layer E, \
            whose ignored-test sweep carries no --skip token this file matches"]
fn a_first_put_and_get_reach_a_peer_that_has_not_told_on_wz_alone() {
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
    for (does, cell) in [
        (
            "put",
            JudgedCell::named("z_publisher_put 0 scene-untold-peer"),
        ),
        (
            "get",
            JudgedCell::named("z_querier_get 0 scene-untold-peer"),
        ),
    ] {
        each_its_own(
            &[cell],
            Answer {
                said: answer(dir.path(), &zenoh_pico_library_dir(), "zenohpico", does),
                own: "answered as sent, and not sent",
            },
            Answer {
                said: answer(dir.path(), wz_libdir, "wz_capi_pico", does),
                own: "sent",
            },
        );
    }
}
