// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! `open-initial-sn` -- the first sequence number a unicast session announces in its OpenAck,
//! read off the wire of each original and of wz in that original's place. A peer listens and a real
//! zenoh-c peer dials it through a recording relay. The listener is a pico program compiled once
//! against the real zenoh-pico and once against `wz-capi-pico`, and a zenoh-c program compiled
//! once against the real zenoh-c and once against `wz-capi-c`; each wz arm is held to the origin
//! its original announced.
//!
//! The zids are drawn afresh every run, so the origins are compared by what they are a function
//! of, read off the same recording: 0, or zenoh's hash of the listener's zid and the dialer's on
//! the ring the InitAck settled (`wz_session_core::initial_sn::zenoh_initial_sn`), or neither. No
//! value is written here; each original's recording is the expected value.
//!
//! zenoh-pico announces 0 (`vendor/zenoh-pico/src/transport/unicast/transport.c` @
//! `param->_initial_sn_tx = param->_initial_sn_tx & !_z_sn_modulo_mask(param->_seq_num_res);`),
//! zenoh the hash (`io/zenoh-transport/src/unicast/establishment/accept.rs` @
//! `let msg = OpenAck {`), so the two originals' recordings differ, and a run where they do not
//! grades nothing.
//!
//! ## The oracles are build products
//!
//! `libzenohpico.so` and the zenoh-c library are the `zenoh-pico` and `zenoh-c` test fixtures,
//! and the dialer is a real zenoh-c peer, so the row belongs to Layer C1cc.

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
use wz_session_core::initial_sn::zenoh_initial_sn;
use wz_session_core::multicast_params::{unpack_res_cbyte, PROTOCOL_DEFAULT_RESOLUTION};
use wz_session_core::passive::Direction;
use wz_session_core::sn::wire::mask_from_res;

/// The ports the recording is laid out on. The peer listens, so it is the low endpoint and its
/// half is `Direction::A`: asserted where the recording is read.
const DIALER_PORT: u16 = 40_000;
const LISTENER_PORT: u16 = 7447;

/// The pico listener: a peer listening at `argv[1]` for a while.
const PICO_LISTENER_SRC: &str = r#"
#include <stdio.h>
#include <zenoh-pico.h>

int main(int argc, char **argv) {
    setvbuf(stdout, NULL, _IONBF, 0);
    if (argc < 2) {
        return 2;
    }
    z_owned_config_t config;
    z_config_default(&config);
    zp_config_insert(z_loan_mut(config), Z_CONFIG_MODE_KEY, "peer");
    zp_config_insert(z_loan_mut(config), Z_CONFIG_LISTEN_KEY, argv[1]);
    z_owned_session_t s;
    if (z_open(&s, z_move(config), NULL) < 0) {
        printf("listener open failed\n");
        return 0;
    }
    printf("listener open\n");
    z_sleep_ms(6000);
    z_drop(z_move(s));
    return 0;
}
"#;

/// The zenoh-c listener: the pico one's twin in zenoh-c's interface.
const ZENOH_C_LISTENER_SRC: &str = r#"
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
        printf("listener open failed\n");
        return 0;
    }
    printf("listener open\n");
    sleep(6);
    z_drop(z_move(s));
    return 0;
}
"#;

/// The dialer, always the real zenoh-c: a peer that dials `argv[1]`, holds the session a moment
/// and closes it.
const DIALER_SRC: &str = r#"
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
    zc_config_insert_json5(z_loan_mut(config), "listen/endpoints", "[]");
    snprintf(buf, sizeof buf, "[\"%s\"]", argv[1]);
    zc_config_insert_json5(z_loan_mut(config), "connect/endpoints", buf);
    z_owned_session_t s;
    if (z_open(&s, z_move(config), NULL) < 0) {
        printf("dialer open failed\n");
        return 0;
    }
    printf("dialer open\n");
    usleep(500 * 1000);
    z_drop(z_move(s));
    return 0;
}
"#;

/// Compile the pico listener against upstream's headers, linked to `libname` in `libdir`.
fn compile_pico_listener(out_dir: &Path, libdir: &Path, libname: &str, arm: &str) -> PathBuf {
    let src = out_dir.join(format!("pico_listener_{arm}.c"));
    std::fs::write(&src, PICO_LISTENER_SRC).expect("write the pico listener source");
    let exe = out_dir.join(format!("pico_listener_{arm}"));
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
        "{arm}: the pico listener failed to build against {libname}:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    exe
}

/// Compile `source`, a zenoh-c program named `name`, into `out_dir` linked to `link` in
/// `libdir`.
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

/// What an announced origin is a function of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Origin {
    /// 0 whatever the zids.
    Zero,
    /// zenoh's hash of the announcing side's zid and its peer's, on the settled ring.
    ZidHash,
    /// Neither: the value itself, which no other arm is expected to announce.
    Other(u64),
}

/// What the listener's OpenAck on `recording` announces, by what it is a function of.
fn listener_origin(recording: &Recording, arm: &str) -> Origin {
    let segments = recording.lock().expect("recording lock").clone();
    let pcap = synthesise_pcap(&segments, DIALER_PORT, LISTENER_PORT);
    let dissection = Dissection::from_pcap(&pcap).expect("the synthesised pcap parses");
    let flows = dissection.flows();
    assert_eq!(flows.len(), 1, "{arm}: one relayed connection is one flow");
    let flow = &flows[0];
    assert_eq!(
        (flow.flow.low.port, flow.flow.high.port),
        (u32::from(LISTENER_PORT), u32::from(DIALER_PORT)),
        "{arm}: the listener must be the LOW endpoint, so its half is A"
    );
    let (mut dialer_zid, mut listener_zid, mut res, mut announced) = (None, None, None, None);
    for frame in flow.frames().iter() {
        match (&frame.frame, frame.direction) {
            (
                Ok(InboundFrame::Init {
                    is_ack: false,
                    body,
                    ..
                }),
                Direction::B,
            ) => {
                dialer_zid = Some(body.zid.as_slice().to_vec());
            }
            (
                Ok(InboundFrame::Init {
                    is_ack: true, body, ..
                }),
                Direction::A,
            ) => {
                listener_zid = Some(body.zid.as_slice().to_vec());
                res = Some(body.s.map_or(PROTOCOL_DEFAULT_RESOLUTION, |s| {
                    unpack_res_cbyte(s.sn_res).0
                }));
            }
            (
                Ok(InboundFrame::Open {
                    is_ack: true, body, ..
                }),
                Direction::A,
            ) => {
                announced = Some(body.initial_sn);
            }
            _ => {}
        }
    }
    let (Some(dialer), Some(listener), Some(res), Some(announced)) =
        (dialer_zid, listener_zid, res, announced)
    else {
        panic!("{arm}: the recording lacks the InitSyn, the InitAck or the OpenAck");
    };
    if announced == 0 {
        Origin::Zero
    } else if announced == zenoh_initial_sn(&listener, &dialer, mask_from_res(res)) {
        Origin::ZidHash
    } else {
        Origin::Other(announced)
    }
}

/// One arm: `listener` behind a recording relay, dialled once by `dialer`; what its OpenAck
/// announced, and what the two programs printed, which only a failure shows.
fn run_arm(listener: &Path, dialer: &Path, arm: &str) -> (Origin, String) {
    let port = wz_host_test_support::free_port();
    let mut listener_out = tempfile::tempfile().expect("the listener's capture");
    let listener_child = ChildGuard::wrap(
        format!("{arm} listener"),
        Command::new(listener)
            .arg(format!("tcp/127.0.0.1:{port}"))
            .stdout(listener_out.try_clone().expect("dup stdout handle"))
            .stderr(listener_out.try_clone().expect("dup stderr handle"))
            .spawn()
            .unwrap_or_else(|e| panic!("{arm}: failed to run the listener: {e}")),
    );
    wait_for_line(
        &mut listener_out,
        "listener open",
        Duration::from_secs(15),
        &format!("{arm} listener"),
    );
    let (tap_port, recording) = tap_proxy(port);
    let out = Command::new(dialer)
        .arg(format!("tcp/127.0.0.1:{tap_port}"))
        .output_bounded()
        .unwrap_or_else(|e| panic!("{arm}: failed to run the dialer: {e}"));
    std::thread::sleep(Duration::from_millis(300));
    drop(listener_child);
    let evidence = format!(
        "--- dialer ---\n{}{}\n--- listener ---\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
        read_captured(&mut listener_out)
    );
    (listener_origin(&recording, arm), evidence)
}

/// Each wz arm announces in its OpenAck the origin its original does: 0 under the pico interface,
/// zenoh's hash of the two zids under zenoh-c's. Turned red by a session that hashes under
/// `open-initial-sn` = `zero`, or announces 0 under `zid-hash`.
// wz-proves: none -- grades the Open's origin of both wz interfaces against both originals
#[test]
#[ignore = "cc-compiles a listener against both pico and both zenoh-c libraries and dials each \
            with a real zenoh-c peer; run by run-ci Layer C1cc"]
fn an_open_announces_the_origin_its_original_does_on_wz_and_on_the_original() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (zc_include, _libdir, _examples) = zenoh_c_oracle();
    let zc_libdir = zenoh_c_shared_library()
        .parent()
        .expect("libzenohc.so has a parent")
        .to_path_buf();
    let dialer = compile_zenoh_c(
        "initial_sn_dialer",
        DIALER_SRC,
        dir.path(),
        &zc_include,
        &zc_libdir,
        "zenohc",
    );
    let pico_lib = wz_capi_pico_cdylib();
    let pico_wz_libdir = pico_lib.parent().expect("cdylib has a parent");
    let capi_c_lib = wz_capi_c_cdylib();
    let capi_c_libdir = capi_c_lib.parent().expect("cdylib has a parent");
    let pico_reference = compile_pico_listener(
        dir.path(),
        &zenoh_pico_library_dir(),
        "zenohpico",
        "reference",
    );
    let pico_wz = compile_pico_listener(dir.path(), pico_wz_libdir, "wz_capi_pico", "wz");
    let zc_reference = compile_zenoh_c(
        "initial_sn_listener_reference",
        ZENOH_C_LISTENER_SRC,
        dir.path(),
        &zc_include,
        &zc_libdir,
        "zenohc",
    );
    let zc_wz = compile_zenoh_c(
        "initial_sn_listener_wz",
        ZENOH_C_LISTENER_SRC,
        dir.path(),
        &zc_include,
        capi_c_libdir,
        "wz_capi_c",
    );

    let (pico, pico_evidence) = run_arm(&pico_reference, &dialer, "zenoh-pico");
    let (zenoh_c, zenoh_c_evidence) = run_arm(&zc_reference, &dialer, "zenoh-c");
    assert_ne!(
        pico, zenoh_c,
        "the two originals announced origins of one kind, so this row tells nothing apart:\n\
         --- zenoh-pico ---\n{pico_evidence}\n--- zenoh-c ---\n{zenoh_c_evidence}"
    );
    let (wz_pico, wz_pico_evidence) = run_arm(&pico_wz, &dialer, "wz pico");
    assert_eq!(
        wz_pico, pico,
        "wz under the pico interface announced another origin than zenoh-pico:\n--- wz ---\n\
         {wz_pico_evidence}"
    );
    let (wz_zenoh_c, wz_zenoh_c_evidence) = run_arm(&zc_wz, &dialer, "wz zenoh-c");
    assert_eq!(
        wz_zenoh_c, zenoh_c,
        "wz under the zenoh-c interface announced another origin than zenoh-c:\n--- wz ---\n\
         {wz_zenoh_c_evidence}"
    );
}
