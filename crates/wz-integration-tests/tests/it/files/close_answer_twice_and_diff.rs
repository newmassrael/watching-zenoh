// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! `loss-close` on a peer's Close -- whether a client answers the Close its peer sends with a
//! Close of its own, read off the wire of each original and of wz in that original's place. A
//! client dials a stock zenoh-c peer through a recording relay; the peer closes its session once
//! the client is up, and the recording counts the Closes the client wrote after it. The client is
//! a pico program compiled once against the real zenoh-pico and once against `wz-capi-pico`, and
//! a zenoh-c program compiled once against the real zenoh-c and once against `wz-capi-c`; each
//! wz arm is held to its original's count. No count is written here: each original's recording is
//! the expected value.
//!
//! zenoh-pico's client reads a Close as a failed read
//! (`vendor/zenoh-pico/src/transport/unicast/rx.c` @ `ret = _Z_ERR_CONNECTION_CLOSED;`) and
//! closes its transport with EXPIRED on that failure
//! (`vendor/zenoh-pico/src/transport/unicast/lease.c` @
//! `_z_unicast_transport_close(ztu, _Z_CLOSE_EXPIRED);`); zenoh lets the link go with nothing
//! written, so the two originals' recordings differ, and a run where they do not grades nothing.
//!
//! ## The oracles are build products
//!
//! `libzenohpico.so` and the zenoh-c library are the `zenoh-pico` and `zenoh-c` test fixtures,
//! and the peer that closes is a real zenoh-c peer, so the row belongs to Layer C1cc.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use wz_capture::Dissection;
use wz_integration_tests::bounded::BoundedOutput as _;
use wz_integration_tests::common::{
    baked_library_dir, compile_zenoh_c_example, read_captured, wz_capi_c_cdylib,
    wz_capi_pico_cdylib, zenoh_c_oracle, zenoh_c_shared_library, zenoh_pico_include_dirs,
    zenoh_pico_library_dir, ChildGuard,
};
use wz_integration_tests::wire_tap::{synthesise_pcap, tap_proxy, Recording};
use wz_session_core::inbound::InboundFrame;
use wz_session_core::passive::Direction;

/// The ports the recording is laid out on. The closing peer listens, so it is the low endpoint
/// and its half is `Direction::A`: asserted where the recording is read.
const CLIENT_PORT: u16 = 40_000;
const SERVER_PORT: u16 = 7447;

/// The pico client: dials `argv[1]` and outlives its peer's close.
const PICO_CLIENT_SRC: &str = r#"
#include <stdio.h>
#include <zenoh-pico.h>

int main(int argc, char **argv) {
    setvbuf(stdout, NULL, _IONBF, 0);
    if (argc < 2) {
        return 2;
    }
    z_owned_config_t config;
    z_config_default(&config);
    zp_config_insert(z_loan_mut(config), Z_CONFIG_MODE_KEY, "client");
    zp_config_insert(z_loan_mut(config), Z_CONFIG_CONNECT_KEY, argv[1]);
    z_owned_session_t s;
    if (z_open(&s, z_move(config), NULL) < 0) {
        printf("client open failed\n");
        return 0;
    }
    printf("client open\n");
    z_sleep_ms(10000);
    z_drop(z_move(s));
    return 0;
}
"#;

/// The zenoh-c client: the pico one's twin in zenoh-c's interface.
const ZENOH_C_CLIENT_SRC: &str = r#"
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
    zc_config_insert_json5(z_loan_mut(config), "mode", "\"client\"");
    zc_config_insert_json5(z_loan_mut(config), "scouting/multicast/enabled", "false");
    snprintf(buf, sizeof buf, "[\"%s\"]", argv[1]);
    zc_config_insert_json5(z_loan_mut(config), "connect/endpoints", buf);
    z_owned_session_t s;
    if (z_open(&s, z_move(config), NULL) < 0) {
        printf("client open failed\n");
        return 0;
    }
    printf("client open\n");
    sleep(10);
    z_drop(z_move(s));
    return 0;
}
"#;

/// The stock peer that closes: listens on `argv[1]`, closes its session three seconds after its
/// open and says so.
const SERVER_SRC: &str = r#"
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
    zc_config_insert_json5(z_loan_mut(config), "mode", "\"peer\"");
    zc_config_insert_json5(z_loan_mut(config), "scouting/multicast/enabled", "false");
    snprintf(buf, sizeof buf, "[\"%s\"]", argv[1]);
    zc_config_insert_json5(z_loan_mut(config), "listen/endpoints", buf);
    z_owned_session_t s;
    if (z_open(&s, z_move(config), NULL) < 0) {
        printf("server open failed\n");
        return 0;
    }
    printf("server open\n");
    sleep(3);
    z_drop(z_move(s));
    printf("server closed\n");
    sleep(3);
    return 0;
}
"#;

/// Compile the pico client against upstream's headers, linked to `libname` in `libdir`.
fn compile_pico_client(out_dir: &Path, libdir: &Path, libname: &str, arm: &str) -> PathBuf {
    let src = out_dir.join(format!("pico_close_client_{arm}.c"));
    std::fs::write(&src, PICO_CLIENT_SRC).expect("write the pico source");
    let exe = out_dir.join(format!("pico_close_client_{arm}"));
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
        "{arm}: the pico client failed to build against {libname}:\n{}",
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

/// How many Closes the client wrote after the server's first one on `recording`.
fn closes_answered(recording: &Recording, arm: &str) -> usize {
    let segments = recording.lock().expect("recording lock").clone();
    let pcap = synthesise_pcap(&segments, CLIENT_PORT, SERVER_PORT);
    let dissection = Dissection::from_pcap(&pcap).expect("the synthesised pcap parses");
    let flows = dissection.flows();
    assert_eq!(flows.len(), 1, "{arm}: one relayed connection is one flow");
    let flow = &flows[0];
    assert_eq!(
        (flow.flow.low.port, flow.flow.high.port),
        (u32::from(SERVER_PORT), u32::from(CLIENT_PORT)),
        "{arm}: the server must be the LOW endpoint, so its half is A"
    );
    let mut server_closed = false;
    let mut answered = 0;
    for frame in flow.frames().iter() {
        match (&frame.frame, frame.direction) {
            (Ok(InboundFrame::Close { .. }), Direction::A) => server_closed = true,
            (Ok(InboundFrame::Close { .. }), Direction::B) if server_closed => answered += 1,
            _ => {}
        }
    }
    assert!(
        server_closed,
        "{arm}: CONTROL: the server closed with a Close"
    );
    answered
}

/// One arm: `client` dials the stock server through a recording relay and the server closes;
/// how many Closes the client answered with, and what the programs printed.
fn run_arm(client: &Path, server: &Path, arm: &str) -> (usize, String) {
    let port = wz_host_test_support::free_port();
    let (_server, mut served) = spawn(
        server,
        &[format!("tcp/127.0.0.1:{port}")],
        &format!("{arm} server"),
    );
    wait_for_line(
        &mut served,
        "server open",
        Duration::from_secs(15),
        &format!("{arm} server"),
    );
    let (tap_port, recording) = tap_proxy(port);
    let (_client, mut dialled) = spawn(
        client,
        &[format!("tcp/127.0.0.1:{tap_port}")],
        &format!("{arm} client"),
    );
    wait_for_line(
        &mut dialled,
        "client open",
        Duration::from_secs(15),
        &format!("{arm} client"),
    );
    wait_for_line(
        &mut served,
        "server closed",
        Duration::from_secs(15),
        &format!("{arm} server"),
    );
    // The client's answer, if any, follows the server's Close at once.
    std::thread::sleep(Duration::from_secs(1));
    let answered = closes_answered(&recording, arm);
    let evidence = format!(
        "--- client ---\n{}\n--- server ---\n{}",
        read_captured(&mut dialled),
        read_captured(&mut served)
    );
    (answered, evidence)
}

/// Each wz arm answers its peer's Close as its original does: with a Close under the pico
/// interface, with nothing under zenoh-c's. Turned red by a client session that answers a peer's
/// Close whatever its `loss-close` policy says, or never answers it.
// wz-proves: none -- grades a client's answer to its peer's Close of both wz interfaces against both originals
#[test]
#[ignore = "cc-compiles a client against both pico and both zenoh-c libraries and records its \
            answer to a real zenoh-c peer's Close; run by run-ci Layer C1cc"]
fn a_client_answers_its_peers_close_as_its_original_does_on_wz_and_on_the_original() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (zc_include, _libdir, _examples) = zenoh_c_oracle();
    let zc_libdir = zenoh_c_shared_library()
        .parent()
        .expect("libzenohc.so has a parent")
        .to_path_buf();
    let server = compile_zenoh_c(
        "close_server",
        SERVER_SRC,
        dir.path(),
        &zc_include,
        &zc_libdir,
        "zenohc",
    );
    let pico_lib = wz_capi_pico_cdylib();
    let pico_wz_libdir = pico_lib.parent().expect("cdylib has a parent");
    let capi_c_lib = wz_capi_c_cdylib();
    let capi_c_libdir = capi_c_lib.parent().expect("cdylib has a parent");
    let pico_reference = compile_pico_client(
        dir.path(),
        &zenoh_pico_library_dir(),
        "zenohpico",
        "reference",
    );
    let pico_wz = compile_pico_client(dir.path(), pico_wz_libdir, "wz_capi_pico", "wz");
    let zc_reference = compile_zenoh_c(
        "close_client_reference",
        ZENOH_C_CLIENT_SRC,
        dir.path(),
        &zc_include,
        &zc_libdir,
        "zenohc",
    );
    let zc_wz = compile_zenoh_c(
        "close_client_wz",
        ZENOH_C_CLIENT_SRC,
        dir.path(),
        &zc_include,
        capi_c_libdir,
        "wz_capi_c",
    );

    let (pico, pico_evidence) = run_arm(&pico_reference, &server, "zenoh-pico");
    let (zenoh_c, zenoh_c_evidence) = run_arm(&zc_reference, &server, "zenoh-c");
    assert_ne!(
        pico, zenoh_c,
        "the two originals answered their peer's Close alike, so this row tells nothing apart:\n\
         --- zenoh-pico ---\n{pico_evidence}\n--- zenoh-c ---\n{zenoh_c_evidence}"
    );
    let (wz_pico, wz_pico_evidence) = run_arm(&pico_wz, &server, "wz pico");
    assert_eq!(
        wz_pico, pico,
        "wz under the pico interface answered otherwise than zenoh-pico:\n{wz_pico_evidence}"
    );
    let (wz_zenoh_c, wz_zenoh_c_evidence) = run_arm(&zc_wz, &server, "wz zenoh-c");
    assert_eq!(
        wz_zenoh_c, zenoh_c,
        "wz under the zenoh-c interface answered otherwise than zenoh-c:\n{wz_zenoh_c_evidence}"
    );
}
