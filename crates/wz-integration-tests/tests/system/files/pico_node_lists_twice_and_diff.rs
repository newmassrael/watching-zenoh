// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Which of a session's two node lists names the node it is linked to, on wz's pico ABI and on the
//! real `libzenohpico.so`.
//!
//! One program opens a session of the mode it is given to a peer and counts what
//! `z_info_routers_zid` and `z_info_peers_zid` hand of it. The peer is this test, which answers
//! the handshake, so the link is up when the open returns. A peer's two lists are held equal on both
//! libraries. A client's are the cell `z_info_routers_zid 0 scene-client-of-a-peer` and the
//! cell `z_info_peers_zid 0 scene-client-of-a-peer`, each library held to its own.
//!
//! A second program holds a peer that listens and a client that dials it, and counts what the
//! listening one's two lists hand once the client's put reached it: the cell
//! `z_info_peers_zid 0 scene-peer-of-a-client`.

use std::path::{Path, PathBuf};
use std::process::Command;

use wz_codegen_build::{enter_network, libtest_name, NetworkRun, BASE_NETWORK};
use wz_integration_tests::bounded::BoundedOutput as _;
use wz_integration_tests::common::{
    compile_pico_source, wz_capi_pico_cdylib, zenoh_pico_include_dirs, zenoh_pico_library_dir,
    zenoh_pico_shared_library, PicoLibraryForm,
};
use wz_integration_tests::two_libraries::{each_its_own, Answer, JudgedCell};

use super::one_dialled_peer::run_dialling;

/// A session of the mode and to the endpoint the command line gives.
const PROBE: &str = r#"#include <stdio.h>
#include "zenoh-pico.h"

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
    if (argc < 3) { fprintf(stderr, "usage: probe <mode> <endpoint>\n"); return 2; }

    z_owned_config_t config;
    z_config_default(&config);
    if (zp_config_insert(z_loan_mut(config), Z_CONFIG_MODE_KEY, argv[1]) < 0) return 1;
    if (zp_config_insert(z_loan_mut(config), Z_CONFIG_CONNECT_KEY, argv[2]) < 0) return 1;
    z_owned_session_t session;
    z_result_t rc = z_open(&session, z_move(config), NULL);
    if (rc < 0) { printf("open=%d\n", (int)rc); return 1; }

    printf("routers=%d\n", listed(z_info_routers_zid, z_loan(session)));
    printf("peers=%d\n", listed(z_info_peers_zid, z_loan(session)));
    z_drop(z_move(session));
    return 0;
}
"#;

/// A peer listening at the endpoint the command line gives and a client that dials it, in one
/// process. A put of the client's the peer took says the peer holds the link.
const LISTENING: &str = r#"#include <stdatomic.h>
#include <stdio.h>
#include "zenoh-pico.h"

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

static atomic_int heard;

static void on_sample(z_loaned_sample_t *sample, void *context) {
    (void)sample;
    (void)context;
    atomic_store(&heard, 1);
}

static z_result_t opened(z_owned_session_t *session, const char *mode, uint8_t key, const char *endpoint) {
    z_owned_config_t config;
    z_config_default(&config);
    if (zp_config_insert(z_loan_mut(config), Z_CONFIG_MODE_KEY, mode) < 0) return -1;
    if (zp_config_insert(z_loan_mut(config), key, endpoint) < 0) return -1;
    return z_open(session, z_move(config), NULL);
}

int main(int argc, char **argv) {
    if (argc < 2) { fprintf(stderr, "usage: probe <endpoint>\n"); return 2; }

    z_owned_session_t peer, client;
    z_result_t rc = opened(&peer, "peer", Z_CONFIG_LISTEN_KEY, argv[1]);
    if (rc < 0) { printf("listen=%d\n", (int)rc); return 1; }
    z_view_keyexpr_t key;
    z_view_keyexpr_from_str(&key, "demo/lists");
    z_owned_closure_sample_t callback;
    z_closure_sample(&callback, on_sample, NULL, NULL);
    z_owned_subscriber_t subscriber;
    rc = z_declare_subscriber(z_loan(peer), &subscriber, z_loan(key), z_move(callback), NULL);
    if (rc < 0) { printf("subscribe=%d\n", (int)rc); return 1; }
    rc = opened(&client, "client", Z_CONFIG_CONNECT_KEY, argv[1]);
    if (rc < 0) { printf("dial=%d\n", (int)rc); return 1; }

    for (int puts = 0; atomic_load(&heard) == 0 && puts < 1000; puts++) {
        z_owned_bytes_t payload;
        z_bytes_copy_from_str(&payload, "up");
        z_put(z_loan(client), z_loan(key), z_move(payload), NULL);
        z_sleep_ms(10);
    }
    if (atomic_load(&heard) == 0) { printf("unheard\n"); return 1; }

    printf("routers=%d\n", listed(z_info_routers_zid, z_loan(peer)));
    printf("peers=%d\n", listed(z_info_peers_zid, z_loan(peer)));
    z_drop(z_move(client));
    z_drop(z_move(subscriber));
    z_drop(z_move(peer));
    return 0;
}
"#;

/// The program `probe` of the library in `libdir`, run to its end with `argument` and the address of
/// this test as the peer it dials: what it prints, and what its session said to the peer once open.
pub(super) fn run(probe: &Path, libdir: &Path, argument: &str) -> (String, Vec<u8>) {
    let (status, stdout, said) = run_dialling(|address| {
        let mut command = Command::new(probe);
        command
            .args([argument, &format!("tcp/{address}")])
            .env("LD_LIBRARY_PATH", libdir);
        command
    });
    assert!(
        status.success(),
        "{} failed for {argument}, and said:\n{stdout}",
        probe.display()
    );
    (stdout, said)
}

/// What the program of the library in `libdir` lists of a session of `mode`.
fn lists(probe: &Path, libdir: &Path, mode: &str) -> String {
    run(probe, libdir, mode).0
}

/// The C program `source` compiled against the library `name` of `libdir`, in a directory of its own
/// in `dir`.
pub(super) fn compiled(dir: &Path, libdir: &Path, name: &str, source: &str) -> PathBuf {
    let dir = dir.join(name);
    std::fs::create_dir_all(&dir).expect("the build directory of one library");
    let src = dir.join("probe.c");
    std::fs::write(&src, source).expect("write the probe source");
    compile_pico_source(&src, &dir, &zenoh_pico_include_dirs(), libdir, name)
        .unwrap_or_else(|diag| panic!("the probe does not link against {name}\n{diag}"))
}

/// A client linked to a peer lists it under the peers on wz, as zenoh-pico's header promises, and
/// under the routers on zenoh-pico, whose body lists by the session's own role; a peer linked to a
/// peer lists it under the peers on both. Turned red by either library naming the node in another
/// list.
// wz-proves: api-compat-pico wz->pico partial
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
    let pico_libdir = zenoh_pico_library_dir();
    let on_wz = compiled(dir.path(), wz_libdir, "wz_capi_pico", PROBE);
    let on_pico = compiled(dir.path(), &pico_libdir, "zenohpico", PROBE);

    let answers = |routers: u8, peers: u8| format!("routers={routers}\npeers={peers}\n");
    each_its_own(
        &[
            JudgedCell::named("z_info_routers_zid 0 scene-client-of-a-peer"),
            JudgedCell::named("z_info_peers_zid 0 scene-client-of-a-peer"),
        ],
        Answer {
            said: lists(&on_pico, &pico_libdir, "client"),
            own: answers(1, 0),
        },
        Answer {
            said: lists(&on_wz, wz_libdir, "client"),
            own: answers(0, 1),
        },
    );
    assert_eq!(lists(&on_pico, &pico_libdir, "peer"), answers(0, 1));
    assert_eq!(lists(&on_wz, wz_libdir, "peer"), answers(0, 1));
}

/// A client that dialled a peer is no peer of it, as the header's word is, and no router: neither
/// list of wz's names it, where zenoh-pico's body hands every node a peer's session holds as a
/// peer. Turned red by a peers' list of every node that is no router. The program listens on a port
/// of a network of the test's own.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "links the CMake-built libzenohpico.so oracle; run by run-ci Layer E, \
            whose ignored-test sweep carries no --skip token this file matches"]
fn a_peer_lists_no_client_that_dialled_it_on_wz_alone() {
    if enter_network(
        BASE_NETWORK,
        &libtest_name!(a_peer_lists_no_client_that_dialled_it_on_wz_alone),
        &[
            wz_codegen_build::ZENOH_PICO_FIXTURE,
            PicoLibraryForm::stated().fixture(),
        ],
    ) == NetworkRun::RanInChild
    {
        return;
    }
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
    let lists = |libdir: &Path, name: &str| {
        let probe = compiled(dir.path(), libdir, name, LISTENING);
        let run = Command::new(&probe)
            .arg("tcp/127.0.0.1:7447")
            .env("LD_LIBRARY_PATH", libdir)
            .output_bounded()
            .unwrap_or_else(|why| panic!("cannot run {}: {why}", probe.display()));
        String::from_utf8_lossy(&run.stdout).into_owned()
    };

    let answers = |peers: u8| format!("routers=0\npeers={peers}\n");
    each_its_own(
        &[JudgedCell::named(
            "z_info_peers_zid 0 scene-peer-of-a-client",
        )],
        Answer {
            said: lists(&pico_libdir, "zenohpico"),
            own: answers(1),
        },
        Answer {
            said: lists(wz_libdir, "wz_capi_pico"),
            own: answers(0),
        },
    );
}
