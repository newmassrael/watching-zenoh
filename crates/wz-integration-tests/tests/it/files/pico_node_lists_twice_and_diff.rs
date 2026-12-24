// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Which of a session's two node lists names the node it is linked to, on wz's pico ABI and on the
//! real `libzenohpico.so`.
//!
//! One program holds a peer that listens and a client that dialled it, and counts what
//! `z_info_routers_zid` and `z_info_peers_zid` hand of each. The peer's two lists are held equal
//! on both libraries. The client's are the cell `z_info_routers_zid 0 scene-client-of-a-peer` and
//! the cell `z_info_peers_zid 0 scene-client-of-a-peer`, each library held to its own.

use std::path::Path;
use std::process::Command;

use wz_integration_tests::bounded::BoundedOutput as _;
use wz_integration_tests::common::{
    compile_pico_source, wz_capi_pico_cdylib, zenoh_pico_include_dirs, zenoh_pico_library_dir,
    zenoh_pico_shared_library, PortReservation,
};

/// A listening peer and the client that dialled it, in one program.
const PROBE: &str = r#"#include <stdio.h>
#include "zenoh-pico.h"

static int open_session(z_owned_session_t *out, const char *mode, uint8_t key, const char *endpoint) {
    z_owned_config_t config;
    z_config_default(&config);
    if (zp_config_insert(z_loan_mut(config), Z_CONFIG_MODE_KEY, mode) < 0) return -1;
    if (zp_config_insert(z_loan_mut(config), key, endpoint) < 0) return -1;
    if (z_open(out, z_move(config), NULL) < 0) return -1;
    if (zp_start_read_task(z_loan_mut(*out), NULL) < 0) return -1;
    if (zp_start_lease_task(z_loan_mut(*out), NULL) < 0) return -1;
    return 0;
}

static void count(const z_id_t *id, void *context) {
    (void)id;
    (*(int *)context)++;
}

static int listed(z_result_t (*list)(const z_loaned_session_t *, z_moved_closure_zid_t *),
                  const z_loaned_session_t *session) {
    int nodes = 0;
    z_owned_closure_zid_t closure;
    z_closure_zid(&closure, count, NULL, &nodes);
    if (list(session, z_move(closure)) < 0) return -1;
    return nodes;
}

int main(int argc, char **argv) {
    if (argc < 2) { fprintf(stderr, "usage: probe <endpoint>\n"); return 2; }

    z_owned_session_t peer;
    if (open_session(&peer, "peer", Z_CONFIG_LISTEN_KEY, argv[1]) < 0) { printf("open.peer=FAILED\n"); return 1; }
    z_owned_session_t client;
    if (open_session(&client, "client", Z_CONFIG_CONNECT_KEY, argv[1]) < 0) { printf("open.client=FAILED\n"); return 1; }

    /* The peer's end of the link is up some time after the client's open returned. */
    for (int i = 0; i < 500 && listed(z_info_peers_zid, z_loan(peer)) < 1; i++) {
        z_sleep_ms(10);
    }
    printf("peer.routers=%d\n", listed(z_info_routers_zid, z_loan(peer)));
    printf("peer.peers=%d\n", listed(z_info_peers_zid, z_loan(peer)));
    printf("client.routers=%d\n", listed(z_info_routers_zid, z_loan(client)));
    printf("client.peers=%d\n", listed(z_info_peers_zid, z_loan(client)));

    z_drop(z_move(client));
    z_drop(z_move(peer));
    printf("done\n");
    return 0;
}
"#;

/// The probe compiled against the library `name` of `libdir` in `dir`, run to its end: what it printed.
fn run_on(dir: &Path, libdir: &Path, name: &str) -> Vec<String> {
    std::fs::create_dir_all(dir).expect("the build directory of one arm");
    let src = dir.join("wz_pico_node_lists.c");
    std::fs::write(&src, PROBE).expect("write the probe source");
    let probe = compile_pico_source(&src, dir, &zenoh_pico_include_dirs(), libdir, name)
        .unwrap_or_else(|diag| panic!("the node lists probe does not link against {name}\n{diag}"));
    let port = PortReservation::pick();
    let out = Command::new(probe)
        .arg(format!("tcp/127.0.0.1:{}", port.port()))
        .env("LD_LIBRARY_PATH", libdir)
        .output_bounded()
        .unwrap_or_else(|why| panic!("the node lists probe on {name} did not run: {why}"));
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        out.status.success(),
        "the node lists probe failed on {name}, and said:\n{stdout}"
    );
    stdout.lines().map(str::to_owned).collect()
}

/// A client linked to a peer lists it under the peers on wz, as zenoh-pico's header promises, and
/// under the routers on zenoh-pico, whose body lists by the session's own role; the peer it dialled
/// lists it under the peers on both. Turned red by either library naming the node in another list.
#[test]
#[ignore = "links the CMake-built libzenohpico.so oracle; run by run-ci Layer E, \
            whose ignored-test sweep carries no --skip token this file matches"]
fn a_client_lists_the_peer_it_dialled_as_each_library_does() {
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
    let on_wz = run_on(&dir.path().join("wz"), wz_libdir, "wz_capi_pico");
    let on_pico = run_on(
        &dir.path().join("reference"),
        &zenoh_pico_library_dir(),
        "zenohpico",
    );

    let answers = |routers: u8, peers: u8| {
        [
            "peer.routers=0".to_owned(),
            "peer.peers=1".to_owned(),
            format!("client.routers={routers}"),
            format!("client.peers={peers}"),
            "done".to_owned(),
        ]
    };
    assert_eq!(on_pico, answers(1, 0), "zenoh-pico's lists");
    assert_eq!(on_wz, answers(0, 1), "wz's lists");
}
