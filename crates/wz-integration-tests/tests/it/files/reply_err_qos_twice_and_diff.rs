// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! `reply-err-qos` -- the QoS an Err goes at, read off the wire of each original and of wz in that
//! original's place. A queryable that answers every query with an Err listens; a real zenoh-c peer
//! dials it through a recording relay and asks at a QoS of its own (real-time priority, dropping,
//! express). The pico queryable is compiled once against the real zenoh-pico and once against
//! `wz-capi-pico`, the zenoh-c one once against the real zenoh-c and once against `wz-capi-c`, and
//! each wz arm is held to the QoS its original's Err carried. No value is written here: each
//! original's recording is the expected value.
//!
//! zenoh-pico sends an Err at a QoS of its own (`vendor/zenoh-pico/src/net/primitives.c` @
//! `_z_n_qos_t qos = _z_n_qos_make(false, true, Z_PRIORITY_DEFAULT);`), zenoh at the query's
//! (`zenoh/src/api/builders/reply.rs` @ `ext_qos: self.query.inner.qos.into(),`), so the two
//! originals' recordings differ, and a run where they do not is a run where the query's QoS did
//! not reach the queryable, which grades nothing.
//!
//! ## The oracles are build products
//!
//! `libzenohpico.so` and the zenoh-c library are the `zenoh-pico` and `zenoh-c` test fixtures,
//! and the querier is a real zenoh-c peer, so the row belongs to Layer C1cc.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use wz_capture::Dissection;
use wz_codecs::response::ResponseOwnedVariant;
use wz_integration_tests::bounded::BoundedOutput as _;
use wz_integration_tests::common::{
    baked_library_dir, compile_zenoh_c_example, read_captured, wz_capi_c_cdylib,
    wz_capi_pico_cdylib, zenoh_c_oracle, zenoh_c_shared_library, zenoh_pico_include_dirs,
    zenoh_pico_library_dir, ChildGuard,
};
use wz_integration_tests::wire_tap::{synthesise_pcap, tap_proxy, Recording};
use wz_session_core::declare_ext_qos::QOS_EXT_HEADER;
use wz_session_core::ext_nodeid::read_z64_ext;
use wz_session_core::held_list::HeldList;
use wz_session_core::inbound::InboundFrame;
use wz_session_core::network_message::{parse_frame_payload, NetworkMessage};
use wz_session_core::passive::Direction;
use wz_session_core::sample::QosLevel;

/// The key the queryable declares and the querier names.
const KEY: &str = "demo/reply-err-qos";

/// The ports the recording is laid out on. The queryable listens, so it is the low endpoint and
/// its half is `Direction::A`: asserted where the recording is read.
const DIALER_PORT: u16 = 40_000;
const LISTENER_PORT: u16 = 7447;

/// The pico queryable: a peer listening at `argv[1]` that answers every query on `argv[2]`
/// with an Err.
const PICO_QUERYABLE_SRC: &str = r#"
#include <stdio.h>
#include <zenoh-pico.h>

static void on_query(z_loaned_query_t *query, void *context) {
    (void)context;
    z_owned_bytes_t payload;
    z_bytes_copy_from_str(&payload, "refused");
    z_query_reply_err(query, z_move(payload), NULL);
}

int main(int argc, char **argv) {
    setvbuf(stdout, NULL, _IONBF, 0);
    if (argc < 3) {
        return 2;
    }
    z_owned_config_t config;
    z_config_default(&config);
    zp_config_insert(z_loan_mut(config), Z_CONFIG_MODE_KEY, "peer");
    zp_config_insert(z_loan_mut(config), Z_CONFIG_LISTEN_KEY, argv[1]);
    z_owned_session_t s;
    if (z_open(&s, z_move(config), NULL) < 0) {
        printf("queryable open failed\n");
        return 0;
    }
    z_view_keyexpr_t ke;
    z_view_keyexpr_from_str(&ke, argv[2]);
    z_owned_closure_query_t callback;
    z_closure(&callback, on_query, NULL, NULL);
    z_owned_queryable_t queryable;
    int rc = z_declare_queryable(z_loan(s), &queryable, z_loan(ke), z_move(callback), NULL);
    printf("queryable declared rc=%d\n", rc);
    z_sleep_ms(8000);
    z_drop(z_move(queryable));
    z_drop(z_move(s));
    return 0;
}
"#;

/// The zenoh-c queryable: the pico one's twin in zenoh-c's interface.
const ZENOH_C_QUERYABLE_SRC: &str = r#"
#define _GNU_SOURCE
#include <stdio.h>
#include <unistd.h>
#include "zenoh.h"

static void on_query(z_loaned_query_t *query, void *context) {
    (void)context;
    z_owned_bytes_t payload;
    z_bytes_copy_from_str(&payload, "refused");
    z_query_reply_err(query, z_move(payload), NULL);
}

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
    z_owned_session_t s;
    if (z_open(&s, z_move(config), NULL) < 0) {
        printf("queryable open failed\n");
        return 0;
    }
    z_view_keyexpr_t ke;
    z_view_keyexpr_from_str(&ke, argv[2]);
    z_owned_closure_query_t callback;
    z_closure(&callback, on_query, NULL, NULL);
    z_owned_queryable_t queryable;
    int rc = z_declare_queryable(z_loan(s), &queryable, z_loan(ke), z_move(callback), NULL);
    printf("queryable declared rc=%d\n", rc);
    sleep(8);
    z_drop(z_move(queryable));
    z_drop(z_move(s));
    return 0;
}
"#;

/// The querier, always the real zenoh-c: a peer that dials `argv[1]` and asks `argv[2]` once at
/// real-time priority, dropping and express, which is not the QoS zenoh-pico gives an Err.
const QUERIER_SRC: &str = r#"
#define _GNU_SOURCE
#include <stdio.h>
#include <unistd.h>
#include "zenoh.h"

static volatile int done = 0;

static void on_reply(z_loaned_reply_t *reply, void *context) {
    (void)context;
    printf(z_reply_is_ok(reply) ? "reply ok\n" : "reply err\n");
}

static void on_done(void *context) {
    (void)context;
    done = 1;
}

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
    zc_config_insert_json5(z_loan_mut(config), "listen/endpoints", "[]");
    snprintf(buf, sizeof buf, "[\"%s\"]", argv[1]);
    zc_config_insert_json5(z_loan_mut(config), "connect/endpoints", buf);
    z_owned_session_t s;
    if (z_open(&s, z_move(config), NULL) < 0) {
        printf("querier open failed\n");
        return 0;
    }
    usleep(500 * 1000);
    z_view_keyexpr_t ke;
    z_view_keyexpr_from_str(&ke, argv[2]);
    z_get_options_t options;
    z_get_options_default(&options);
    options.priority = Z_PRIORITY_REAL_TIME;
    options.congestion_control = Z_CONGESTION_CONTROL_DROP;
    options.is_express = true;
    options.timeout_ms = 3000;
    z_owned_closure_reply_t callback;
    z_closure(&callback, on_reply, on_done, NULL);
    z_get(z_loan(s), z_loan(ke), "", z_move(callback), &options);
    for (int i = 0; i < 100 && !done; i++) {
        usleep(50 * 1000);
    }
    printf("replies done=%d\n", done);
    z_drop(z_move(s));
    return 0;
}
"#;

/// Compile the pico queryable against upstream's headers, linked to `libname` in `libdir`.
fn compile_pico_queryable(out_dir: &Path, libdir: &Path, libname: &str, arm: &str) -> PathBuf {
    let src = out_dir.join(format!("pico_queryable_{arm}.c"));
    std::fs::write(&src, PICO_QUERYABLE_SRC).expect("write the pico queryable source");
    let exe = out_dir.join(format!("pico_queryable_{arm}"));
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
        "{arm}: the pico queryable failed to build against {libname}:\n{}",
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

/// A message's `ext_qos` as a receiver acts on it: an absent extension is the DEFAULT
/// (`commons/zenoh-codec/src/network/response.rs` @ `let mut ext_qos = ext::QoSType::DEFAULT;`).
fn effective_qos<S: wz_codecs::ext_entry::ExtEntryStorage>(
    exts: Option<&[wz_codecs::ext_entry::ExtEntryOwned<S>]>,
) -> u8 {
    read_z64_ext(exts, QOS_EXT_HEADER)
        .map(|v| v as u8)
        .unwrap_or(QosLevel::DEFAULT.raw)
}

/// The QoS of each Response carrying an Err on the queryable's half of `recording`, in wire
/// order.
fn err_qos_on_the_queryable_half(recording: &Recording) -> Vec<u8> {
    let segments = recording.lock().expect("recording lock").clone();
    let pcap = synthesise_pcap(&segments, DIALER_PORT, LISTENER_PORT);
    let dissection = Dissection::from_pcap(&pcap).expect("the synthesised pcap parses");
    let flows = dissection.flows();
    assert_eq!(flows.len(), 1, "one relayed connection is one flow");
    let flow = &flows[0];
    assert_eq!(
        (flow.flow.low.port, flow.flow.high.port),
        (u32::from(LISTENER_PORT), u32::from(DIALER_PORT)),
        "the queryable (the listener) must be the LOW endpoint, so its half is A"
    );
    let mut errs = Vec::new();
    for frame in flow.frames().iter() {
        if frame.direction != Direction::A {
            continue;
        }
        let Ok(InboundFrame::Frame { payload, .. }) = &frame.frame else {
            continue;
        };
        let Ok(records) = parse_frame_payload(payload) else {
            continue;
        };
        for record in records {
            if let NetworkMessage::Response(r) = record {
                if matches!(r.body, ResponseOwnedVariant::CodecZenohErr(_)) {
                    errs.push(effective_qos(HeldList::entries(&r.extensions)));
                }
            }
        }
    }
    errs
}

/// What one arm came to: the QoS of each Err its queryable sent, and what its programs printed,
/// which only a failure shows.
struct Arm {
    errs: Vec<u8>,
    evidence: String,
}

/// One arm: `queryable` listening behind a recording relay, asked once by `querier`.
fn run_arm(queryable: &Path, querier: &Path, arm: &str) -> Arm {
    let port = wz_host_test_support::free_port();
    let mut queryable_out = tempfile::tempfile().expect("the queryable's capture");
    let queryable_child = ChildGuard::wrap(
        format!("{arm} queryable"),
        Command::new(queryable)
            .arg(format!("tcp/127.0.0.1:{port}"))
            .arg(KEY)
            .stdout(queryable_out.try_clone().expect("dup stdout handle"))
            .stderr(queryable_out.try_clone().expect("dup stderr handle"))
            .spawn()
            .unwrap_or_else(|e| panic!("{arm}: failed to run the queryable: {e}")),
    );
    wait_for_line(
        &mut queryable_out,
        "queryable declared rc=0",
        Duration::from_secs(15),
        &format!("{arm} queryable"),
    );
    let (tap_port, recording) = tap_proxy(port);
    let out = Command::new(querier)
        .arg(format!("tcp/127.0.0.1:{tap_port}"))
        .arg(KEY)
        .output_bounded()
        .unwrap_or_else(|e| panic!("{arm}: failed to run the querier: {e}"));
    // The relay is given the Final's time before the queryable goes.
    std::thread::sleep(Duration::from_millis(300));
    drop(queryable_child);
    let evidence = format!(
        "--- querier ---\n{}{}\n--- queryable ---\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
        read_captured(&mut queryable_out)
    );
    let errs = err_qos_on_the_queryable_half(&recording);
    assert!(
        !errs.is_empty(),
        "{arm}: no Err crossed the relay from the queryable, so there is nothing to compare:\n\
         {evidence}"
    );
    Arm { errs, evidence }
}

/// Each wz arm sends its Err at the QoS its original does: zenoh-pico's own under the pico
/// interface, the query's under zenoh-c's. Turned red by a session that writes an Err at the
/// query's QoS under `reply-err-qos` = `data-block`, or at its own under `query`.
// wz-proves: query-reply-err wz->pico partial
#[test]
#[ignore = "cc-compiles an Err-answering queryable against both pico and both zenoh-c \
            libraries and asks each with a real zenoh-c peer; run by run-ci Layer C1cc"]
fn an_err_goes_at_the_qos_its_original_gives_it_on_wz_and_on_the_original() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (zc_include, _libdir, _examples) = zenoh_c_oracle();
    let zc_libdir = zenoh_c_shared_library()
        .parent()
        .expect("libzenohc.so has a parent")
        .to_path_buf();
    let querier = compile_zenoh_c(
        "err_qos_querier",
        QUERIER_SRC,
        dir.path(),
        &zc_include,
        &zc_libdir,
        "zenohc",
    );
    let pico_lib = wz_capi_pico_cdylib();
    let pico_wz_libdir = pico_lib.parent().expect("cdylib has a parent");
    let capi_c_lib = wz_capi_c_cdylib();
    let capi_c_libdir = capi_c_lib.parent().expect("cdylib has a parent");
    let pico_reference = compile_pico_queryable(
        dir.path(),
        &zenoh_pico_library_dir(),
        "zenohpico",
        "reference",
    );
    let pico_wz = compile_pico_queryable(dir.path(), pico_wz_libdir, "wz_capi_pico", "wz");
    let zc_reference = compile_zenoh_c(
        "err_qos_queryable_reference",
        ZENOH_C_QUERYABLE_SRC,
        dir.path(),
        &zc_include,
        &zc_libdir,
        "zenohc",
    );
    let zc_wz = compile_zenoh_c(
        "err_qos_queryable_wz",
        ZENOH_C_QUERYABLE_SRC,
        dir.path(),
        &zc_include,
        capi_c_libdir,
        "wz_capi_c",
    );

    let pico = run_arm(&pico_reference, &querier, "zenoh-pico");
    let zenoh_c = run_arm(&zc_reference, &querier, "zenoh-c");
    assert_ne!(
        pico.errs, zenoh_c.errs,
        "the two originals sent their Errs at the same QoS, so the query's QoS did not reach \
         them and this row tells nothing apart:\n--- zenoh-pico ---\n{}\n--- zenoh-c ---\n{}",
        pico.evidence, zenoh_c.evidence
    );
    let wz_pico = run_arm(&pico_wz, &querier, "wz pico");
    assert_eq!(
        wz_pico.errs, pico.errs,
        "wz under the pico interface sent its Err at another QoS than zenoh-pico:\n--- wz ---\n{}",
        wz_pico.evidence
    );
    let wz_zenoh_c = run_arm(&zc_wz, &querier, "wz zenoh-c");
    assert_eq!(
        wz_zenoh_c.errs, zenoh_c.errs,
        "wz under the zenoh-c interface sent its Err at another QoS than zenoh-c:\n--- wz ---\n{}",
        wz_zenoh_c.evidence
    );
}
