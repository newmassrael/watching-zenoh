// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! `initial-push-remote` -- whether a peer that meets a router on a link it adds ends its push
//! of declarations to that router with the `DeclareFinal` of the initial interest, read off the
//! wire of each original and of wz in that original's place. A peer listens on a port, so the
//! port is its first transport, and dials a stock zenoh-c router through a recording relay; the
//! recording counts the Finals of the initial interest the peer wrote to the router. The peer is a
//! pico program compiled once against the real zenoh-pico and once against `wz-capi-pico`, and a
//! zenoh-c program compiled once against the real zenoh-c and once against `wz-capi-c`; each wz
//! arm is held to its original's count. No count is written here: each original's recording is
//! the expected value.
//!
//! zenoh-pico pushes to every peer link it adds without reading the remote's role
//! (`vendor/zenoh-pico/src/transport/manager.c` @ `(void)_z_interest_push_declarations_to_peer(`);
//! zenoh's peer pushes to a north-bound peer alone
//! (`zenoh/src/net/routing/hat/peer/mod.rs` @ `let do_initial_interest =`), so the two
//! originals' recordings differ, and a run where they do not grades nothing.
//!
//! ## The oracles are build products
//!
//! `libzenohpico.so` and the zenoh-c library are the `zenoh-pico` and `zenoh-c` test fixtures,
//! and the router is a real zenoh-c router, so the row belongs to Layer C1cc.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use wz_capture::Dissection;
use wz_codecs::declare::DeclareOwnedVariant;
use wz_integration_tests::bounded::BoundedOutput as _;
use wz_integration_tests::common::{
    baked_library_dir, compile_zenoh_c_example, read_captured, wz_capi_c_cdylib,
    wz_capi_pico_cdylib, zenoh_c_oracle, zenoh_c_shared_library, zenoh_pico_include_dirs,
    zenoh_pico_library_dir, ChildGuard,
};
use wz_integration_tests::wire_tap::{synthesise_pcap, tap_proxy, Recording};
use wz_session_core::extbound::INITIAL_INTEREST_ID;
use wz_session_core::inbound::InboundFrame;
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::passive::{Carried, Direction};

/// The ports the recording is laid out on. The router listens, so it is the low endpoint and its
/// half is `Direction::A`: asserted where the recording is read.
const PEER_PORT: u16 = 40_000;
const ROUTER_PORT: u16 = 7447;

/// The pico peer: listens on `argv[1]`, its first transport, dials `argv[2]` beside it and
/// holds the session while the recording is read.
const PICO_PEER_SRC: &str = r#"
#include <stdio.h>
#include <zenoh-pico.h>

int main(int argc, char **argv) {
    setvbuf(stdout, NULL, _IONBF, 0);
    if (argc < 3) {
        return 2;
    }
    z_owned_config_t config;
    z_config_default(&config);
    zp_config_insert(z_loan_mut(config), Z_CONFIG_MODE_KEY, "peer");
    zp_config_insert(z_loan_mut(config), Z_CONFIG_LISTEN_KEY, argv[1]);
    zp_config_insert(z_loan_mut(config), Z_CONFIG_CONNECT_KEY, argv[2]);
    z_owned_session_t s;
    if (z_open(&s, z_move(config), NULL) < 0) {
        printf("peer open failed\n");
        return 0;
    }
    printf("peer open\n");
    z_sleep_ms(8000);
    z_drop(z_move(s));
    return 0;
}
"#;

/// The zenoh-c peer: the pico one's twin in zenoh-c's interface.
const ZENOH_C_PEER_SRC: &str = r#"
#define _GNU_SOURCE
#include <stdio.h>
#include <unistd.h>
#include "zenoh.h"

int main(int argc, char **argv) {
    setvbuf(stdout, NULL, _IONBF, 0);
    if (argc < 3) {
        return 2;
    }
    z_owned_config_t config;
    z_config_default(&config);
    char buf[160];
    zc_config_insert_json5(z_loan_mut(config), "mode", "\"peer\"");
    zc_config_insert_json5(z_loan_mut(config), "scouting/multicast/enabled", "false");
    snprintf(buf, sizeof buf, "[\"%s\"]", argv[1]);
    zc_config_insert_json5(z_loan_mut(config), "listen/endpoints", buf);
    snprintf(buf, sizeof buf, "[\"%s\"]", argv[2]);
    zc_config_insert_json5(z_loan_mut(config), "connect/endpoints", buf);
    z_owned_session_t s;
    if (z_open(&s, z_move(config), NULL) < 0) {
        printf("peer open failed\n");
        return 0;
    }
    printf("peer open\n");
    sleep(8);
    z_drop(z_move(s));
    return 0;
}
"#;

/// The stock router: listens on `argv[1]` and says so.
const ROUTER_SRC: &str = r#"
#define _GNU_SOURCE
#include <stdio.h>
#include <unistd.h>
#include "zenoh.h"

int main(int argc, char **argv) {
    setvbuf(stdout, NULL, _IONBF, 0);
    if (argc < 2) {
        return 2;
    }
    z_owned_config_t config;
    z_config_default(&config);
    char buf[160];
    zc_config_insert_json5(z_loan_mut(config), "mode", "\"router\"");
    zc_config_insert_json5(z_loan_mut(config), "scouting/multicast/enabled", "false");
    snprintf(buf, sizeof buf, "[\"%s\"]", argv[1]);
    zc_config_insert_json5(z_loan_mut(config), "listen/endpoints", buf);
    z_owned_session_t s;
    if (z_open(&s, z_move(config), NULL) < 0) {
        printf("router open failed\n");
        return 0;
    }
    printf("router open\n");
    sleep(15);
    z_drop(z_move(s));
    return 0;
}
"#;

/// Compile the pico peer against upstream's headers, linked to `libname` in `libdir`.
fn compile_pico_peer(out_dir: &Path, libdir: &Path, libname: &str, arm: &str) -> PathBuf {
    let src = out_dir.join(format!("pico_push_peer_{arm}.c"));
    std::fs::write(&src, PICO_PEER_SRC).expect("write the pico source");
    let exe = out_dir.join(format!("pico_push_peer_{arm}"));
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".to_string());
    let mut cmd = Command::new(&cc);
    cmd.arg(&src).arg("-DZENOH_LINUX");
    for inc in zenoh_pico_include_dirs() {
        cmd.arg(format!("-I{}", inc.display()));
    }
    cmd.arg("-o")
        .arg(&exe)
        .arg(format!("-L{}", libdir.display()))
        .arg(format!("-l{libname}"))
        .arg(baked_library_dir(libdir));
    let out = cmd.output_bounded().expect("spawn C compiler");
    assert!(
        out.status.success(),
        "{arm}: the pico peer failed to build against {libname}:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    exe
}

/// Compile `source` as the zenoh-c program `name` into `out_dir`, linked to `link` in `libdir`.
fn compile_zenoh_c(
    name: &str,
    source: &str,
    out_dir: &Path,
    include: &Path,
    libdir: &Path,
    link: &str,
) -> PathBuf {
    let src = out_dir.join(format!("src_{name}"));
    std::fs::create_dir_all(&src).expect("source dir");
    std::fs::write(src.join(format!("{name}.c")), source).expect("write the zenoh-c source");
    let build = out_dir.join(format!("build_{name}"));
    std::fs::create_dir_all(&build).expect("build dir");
    compile_zenoh_c_example(name, &build, include, &src, libdir, link)
        .unwrap_or_else(|d| panic!("{name} does not link against {link}\n{d}"))
}

/// Wait until `capture` carries `needle`.
fn wait_for_line(capture: &mut File, needle: &str, budget: Duration, what: &str) {
    let deadline = Instant::now() + budget;
    while Instant::now() < deadline {
        if read_captured(capture).contains(needle) {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!(
        "{what}: never printed {needle:?}:\n{}",
        read_captured(capture)
    );
}

/// A running program whose output is captured.
fn spawn(program: &Path, args: &[String], what: &str) -> (ChildGuard, File) {
    let capture = tempfile::tempfile().expect("a capture");
    let child = Command::new(program)
        .args(args)
        .stdout(capture.try_clone().expect("dup stdout handle"))
        .stderr(capture.try_clone().expect("dup stderr handle"))
        .spawn()
        .unwrap_or_else(|e| panic!("{what}: failed to run: {e}"));
    (ChildGuard::wrap(what.to_string(), child), capture)
}

/// How many `DeclareFinal`s of the initial interest the peer wrote to the router on `recording`.
fn initial_finals_to_the_router(recording: &Recording, arm: &str) -> usize {
    let segments = recording.lock().expect("recording lock").clone();
    let pcap = synthesise_pcap(&segments, PEER_PORT, ROUTER_PORT);
    let dissection = Dissection::from_pcap(&pcap).expect("the synthesised pcap parses");
    let flows = dissection.flows();
    assert_eq!(flows.len(), 1, "{arm}: one relayed connection is one flow");
    let flow = &flows[0];
    assert_eq!(
        (flow.flow.low.port, flow.flow.high.port),
        (u32::from(ROUTER_PORT), u32::from(PEER_PORT)),
        "{arm}: the router must be the LOW endpoint, so its half is A"
    );
    let mut opened = false;
    let mut finals = 0;
    for frame in flow.frames().iter() {
        match (&frame.frame, frame.direction) {
            (Ok(InboundFrame::Open { .. }), Direction::A) => opened = true,
            (_, Direction::B) => {
                let Carried::Batch(batch) = &frame.carried else {
                    continue;
                };
                finals += batch
                    .messages
                    .iter()
                    .filter(|message| {
                        matches!(
                            message,
                            NetworkMessage::Declare(declare)
                                if matches!(declare.body, DeclareOwnedVariant::CodecZenohDeclFinal(_))
                                    && declare.interest_id.as_option()
                                        == Some(&INITIAL_INTEREST_ID)
                        )
                    })
                    .count();
            }
            _ => {}
        }
    }
    assert!(
        opened,
        "{arm}: CONTROL: the router answered the peer's Open"
    );
    finals
}

/// One arm: `peer` listens on a port of its own and dials the stock router through a recording
/// relay; how many Finals of the initial interest it wrote to the router, and what the programs
/// printed.
fn run_arm(peer: &Path, router: &Path, arm: &str) -> (usize, String) {
    let port = wz_host_test_support::free_port();
    let (_router, mut routed) = spawn(
        router,
        &[format!("tcp/127.0.0.1:{port}")],
        &format!("{arm} router"),
    );
    wait_for_line(
        &mut routed,
        "router open",
        Duration::from_secs(15),
        &format!("{arm} router"),
    );
    let (tap_port, recording) = tap_proxy(port);
    let listen = wz_host_test_support::free_port();
    let (_peer, mut opened) = spawn(
        peer,
        &[
            format!("tcp/127.0.0.1:{listen}"),
            format!("tcp/127.0.0.1:{tap_port}"),
        ],
        &format!("{arm} peer"),
    );
    wait_for_line(
        &mut opened,
        "peer open",
        Duration::from_secs(15),
        &format!("{arm} peer"),
    );
    // The push follows the link's coming up at once; the wait leaves room for a slow one.
    std::thread::sleep(Duration::from_secs(2));
    let finals = initial_finals_to_the_router(&recording, arm);
    let evidence = format!(
        "--- peer ---\n{}\n--- router ---\n{}",
        read_captured(&mut opened),
        read_captured(&mut routed)
    );
    (finals, evidence)
}

/// Each wz arm ends its push to a router it meets beside its first transport as its original
/// does: with the Final of the initial interest under the pico interface, with none under
/// zenoh-c's. Turned red by a peer session that pushes to a router whatever its
/// `initial-push-remote` policy says, or never does.
// wz-proves: none -- grades a peer's push to a router of both wz interfaces against both originals
#[test]
#[ignore = "cc-compiles a peer against both pico and both zenoh-c libraries and records its push \
            to a real zenoh-c router; run by run-ci Layer C1cc"]
fn a_peer_ends_its_push_to_a_router_as_its_original_does_on_wz_and_on_the_original() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (zc_include, _libdir, _examples) = zenoh_c_oracle();
    let zc_libdir = zenoh_c_shared_library()
        .parent()
        .expect("libzenohc.so has a parent")
        .to_path_buf();
    let router = compile_zenoh_c(
        "push_router",
        ROUTER_SRC,
        dir.path(),
        &zc_include,
        &zc_libdir,
        "zenohc",
    );
    let pico_lib = wz_capi_pico_cdylib();
    let pico_wz_libdir = pico_lib.parent().expect("cdylib has a parent");
    let capi_c_lib = wz_capi_c_cdylib();
    let capi_c_libdir = capi_c_lib.parent().expect("cdylib has a parent");
    let pico_reference = compile_pico_peer(
        dir.path(),
        &zenoh_pico_library_dir(),
        "zenohpico",
        "reference",
    );
    let pico_wz = compile_pico_peer(dir.path(), pico_wz_libdir, "wz_capi_pico", "wz");
    let zc_reference = compile_zenoh_c(
        "push_peer_reference",
        ZENOH_C_PEER_SRC,
        dir.path(),
        &zc_include,
        &zc_libdir,
        "zenohc",
    );
    let zc_wz = compile_zenoh_c(
        "push_peer_wz",
        ZENOH_C_PEER_SRC,
        dir.path(),
        &zc_include,
        capi_c_libdir,
        "wz_capi_c",
    );

    let (pico, pico_evidence) = run_arm(&pico_reference, &router, "zenoh-pico");
    let (zenoh_c, zenoh_c_evidence) = run_arm(&zc_reference, &router, "zenoh-c");
    assert_ne!(
        pico, zenoh_c,
        "the two originals ended their push to the router alike, so this row tells nothing \
         apart:\n--- zenoh-pico ---\n{pico_evidence}\n--- zenoh-c ---\n{zenoh_c_evidence}"
    );
    let (wz_pico, wz_pico_evidence) = run_arm(&pico_wz, &router, "wz pico");
    assert_eq!(
        wz_pico, pico,
        "wz under the pico interface pushed otherwise than zenoh-pico:\n{wz_pico_evidence}"
    );
    let (wz_zenoh_c, wz_zenoh_c_evidence) = run_arm(&zc_wz, &router, "wz zenoh-c");
    assert_eq!(
        wz_zenoh_c, zenoh_c,
        "wz under the zenoh-c interface pushed otherwise than zenoh-c:\n{wz_zenoh_c_evidence}"
    );
}
