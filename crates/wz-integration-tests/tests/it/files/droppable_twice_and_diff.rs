// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! `droppable` -- whether a best-effort put whose congestion control blocks is dropped when its
//! link has no room, read off each original and off wz in that original's place. A publisher
//! dials a stock zenoh-c subscriber through a relay that stops reading the publisher's bytes for a
//! while in the middle of a burst of such puts; the subscriber counts what reached it. Each wz arm
//! is held to whether its original delivered the whole burst. No count is written here as the
//! expected value: each original's run is.
//!
//! zenoh drops a best-effort message whatever its congestion control
//! (`commons/zenoh-protocol/src/network/mod.rs` @
//! `!self.is_reliable() || self.congestion_control() == CongestionControl::Drop`); zenoh-pico reads
//! the congestion control alone and a blocking put waits for its link
//! (`vendor/zenoh-pico/src/transport/common/tx.c` @
//! `ret = _z_transport_tx_mutex_lock(ztc, cong_ctrl == Z_CONGESTION_CONTROL_BLOCK);`).
//!
//! ## The oracles are build products
//!
//! `libzenohpico.so` and the zenoh-c library are the `zenoh-pico` and `zenoh-c` test fixtures,
//! and the subscriber is a real zenoh-c peer, so the row belongs to Layer C1cc.

use std::fs::File;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use wz_host_test_support::RefusingPort;
use wz_integration_tests::bounded::{accept_before, BoundedOutput as _, CHILD_RUN_BOUND};
use wz_integration_tests::common::{
    baked_library_dir, compile_zenoh_c_example, read_captured, wz_capi_c_cdylib,
    wz_capi_pico_cdylib, zenoh_c_oracle, zenoh_c_shared_library, zenoh_pico_include_dirs,
    zenoh_pico_library_dir, ChildGuard,
};

/// How many puts the burst holds: more bytes than a loopback connection's buffers take, so the
/// stalled link has no room for the burst's middle.
const BURST: u32 = 100_000;

/// How long the relay stops reading the publisher: short of the five seconds a blocking message
/// waits before its session gives up on its link, so a put that waits is sent once it ends.
const STALL: Duration = Duration::from_secs(3);

/// How long after its open the publisher starts its burst: inside the stall, which starts a
/// second after the open.
const PUBLISH_AFTER_MS: u32 = 2_000;

/// The pico publisher: dials `argv[1]` as a peer and puts `argv[2]` best-effort, blocking puts
/// of 1000 bytes on `demo/drop/x`.
const PICO_PUB_SRC: &str = r#"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <zenoh-pico.h>

static char payload[1000];

int main(int argc, char **argv) {
    setvbuf(stdout, NULL, _IONBF, 0);
    if (argc < 4) {
        return 2;
    }
#if !defined(Z_FEATURE_UNSTABLE_API)
    printf("no best-effort put in this build\n");
    return 0;
#else
    int n = atoi(argv[2]);
    z_owned_config_t config;
    z_config_default(&config);
    zp_config_insert(z_loan_mut(config), Z_CONFIG_MODE_KEY, "peer");
    zp_config_insert(z_loan_mut(config), Z_CONFIG_CONNECT_KEY, argv[1]);
    z_owned_session_t s;
    if (z_open(&s, z_move(config), NULL) < 0) {
        printf("open failed\n");
        return 0;
    }
    printf("open\n");
    z_sleep_ms(atoi(argv[3]));
    memset(payload, 'x', sizeof payload);
    z_view_keyexpr_t ke;
    z_view_keyexpr_from_str(&ke, "demo/drop/x");
    int failed = 0;
    for (int i = 0; i < n; i++) {
        z_put_options_t opts;
        z_put_options_default(&opts);
        opts.reliability = Z_RELIABILITY_BEST_EFFORT;
        opts.congestion_control = Z_CONGESTION_CONTROL_BLOCK;
        z_owned_bytes_t b;
        z_bytes_copy_from_buf(&b, (const uint8_t *)payload, sizeof payload);
        if (z_put(z_loan(s), z_loan(ke), z_move(b), &opts) < 0) {
            failed++;
        }
    }
    printf("published %d failed %d\n", n, failed);
    z_sleep_ms(60000);
    z_drop(z_move(s));
    return 0;
#endif
}
"#;

/// The zenoh-c publisher: the pico one's twin in zenoh-c's interface.
const ZENOH_C_PUB_SRC: &str = r#"
#define _GNU_SOURCE
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include "zenoh.h"

static char payload[1000];

int main(int argc, char **argv) {
    setvbuf(stdout, NULL, _IONBF, 0);
    if (argc < 4) {
        return 2;
    }
#if !defined(Z_FEATURE_UNSTABLE_API)
    printf("no best-effort put in this build\n");
    return 0;
#else
    int n = atoi(argv[2]);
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
        printf("open failed\n");
        return 0;
    }
    printf("open\n");
    usleep((useconds_t)atoi(argv[3]) * 1000);
    memset(payload, 'x', sizeof payload);
    z_view_keyexpr_t ke;
    z_view_keyexpr_from_str(&ke, "demo/drop/x");
    int failed = 0;
    for (int i = 0; i < n; i++) {
        z_put_options_t opts;
        z_put_options_default(&opts);
        opts.reliability = Z_RELIABILITY_BEST_EFFORT;
        opts.congestion_control = Z_CONGESTION_CONTROL_BLOCK;
        z_owned_bytes_t b;
        z_bytes_copy_from_buf(&b, (const uint8_t *)payload, sizeof payload);
        if (z_put(z_loan(s), z_loan(ke), z_move(b), &opts) < 0) {
            failed++;
        }
    }
    printf("published %d failed %d\n", n, failed);
    sleep(60);
    z_drop(z_move(s));
    return 0;
#endif
}
"#;

/// The stock subscriber: listens on `argv[1]` as a peer, counts what reaches `demo/drop/**` and
/// prints the count every tenth of a second.
const SUBSCRIBER_SRC: &str = r#"
#define _GNU_SOURCE
#include <stdatomic.h>
#include <stdio.h>
#include <unistd.h>
#include "zenoh.h"

static atomic_int count;

static void on_sample(z_loaned_sample_t *sample, void *context) {
    (void)sample;
    (void)context;
    atomic_fetch_add(&count, 1);
}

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
        printf("open failed\n");
        return 0;
    }
    z_owned_closure_sample_t callback;
    z_closure(&callback, on_sample, NULL, NULL);
    z_view_keyexpr_t ke;
    z_view_keyexpr_from_str(&ke, "demo/drop/**");
    z_owned_subscriber_t sub;
    if (z_declare_subscriber(z_loan(s), &sub, z_loan(ke), z_move(callback), NULL) < 0) {
        printf("subscribe failed\n");
        return 0;
    }
    printf("open\n");
    for (int i = 0; i < 1200; i++) {
        usleep(100 * 1000);
        printf("count %d\n", atomic_load(&count));
    }
    z_drop(z_move(sub));
    z_drop(z_move(s));
    return 0;
}
"#;

/// Compile the pico publisher against upstream's headers, linked to `libname` in `libdir`.
fn compile_pico(out_dir: &Path, libdir: &Path, libname: &str, arm: &str) -> PathBuf {
    let src = out_dir.join(format!("pico_drop_{arm}.c"));
    std::fs::write(&src, PICO_PUB_SRC).expect("write the pico source");
    let exe = out_dir.join(format!("pico_drop_{arm}"));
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
        "{arm}: the pico publisher failed to build against {libname}:\n{}",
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

/// A relay of one connection to `upstream` that stops reading the dialler's bytes while
/// `stalled` is set, so the dialler's link has no room once the buffers between them are full.
/// Its number is held for as long as the answer is: a redial past the one connection is refused,
/// not answered by whatever took a number let go.
fn stalling_relay(upstream: u16, stalled: Arc<AtomicBool>) -> RefusingPort {
    let held = wz_host_test_support::refusing_port();
    let listener = held.listen();
    std::thread::spawn(move || {
        // The dialler is a program the test started, which can die before it dials.
        let Some(dialler) = accept_before(&listener, Instant::now() + CHILD_RUN_BOUND) else {
            return;
        };
        drop(listener);
        let Ok(subscriber) = TcpStream::connect(("127.0.0.1", upstream)) else {
            return;
        };
        let (from_dialler, to_subscriber) = (
            dialler.try_clone().expect("clone"),
            subscriber.try_clone().expect("clone"),
        );
        let up = std::thread::spawn(move || pump(from_dialler, to_subscriber, Some(stalled)));
        pump(subscriber, dialler, None);
        let _ = up.join();
    });
    held
}

/// Carry `from`'s bytes to `to` until `from` ends, reading nothing while `stall` is set.
fn pump(mut from: TcpStream, mut to: TcpStream, stall: Option<Arc<AtomicBool>>) {
    let mut buf = [0u8; 16 * 1024];
    loop {
        if stall.as_ref().is_some_and(|s| s.load(Ordering::Acquire)) {
            std::thread::sleep(Duration::from_millis(5));
            continue;
        }
        match from.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if to.write_all(&buf[..n]).is_err() {
                    break;
                }
            }
        }
    }
    let _ = to.shutdown(Shutdown::Write);
}

/// The last count the subscriber printed.
fn last_count(capture: &mut File) -> u32 {
    read_captured(capture)
        .lines()
        .filter_map(|line| line.strip_prefix("count "))
        .filter_map(|n| n.trim().parse().ok())
        .next_back()
        .unwrap_or(0)
}

/// What one arm came to: how many of the burst's puts reached the subscriber, and what the
/// publisher printed, which only a failure shows.
struct Run {
    delivered: u32,
    evidence: String,
}

/// One arm: `publisher` dials the stock subscriber through a relay that stalls the burst.
fn run_arm(publisher: &Path, subscriber: &Path, arm: &str) -> Run {
    let port = wz_host_test_support::free_port();
    let (_subscriber, mut counted) = spawn(
        subscriber,
        &[format!("tcp/127.0.0.1:{port}")],
        &format!("{arm} subscriber"),
    );
    wait_for_line(
        &mut counted,
        "open\n",
        Duration::from_secs(15),
        &format!("{arm} subscriber"),
    );
    let stalled = Arc::new(AtomicBool::new(false));
    let relay = stalling_relay(port, Arc::clone(&stalled));
    let argv = [
        format!("tcp/127.0.0.1:{}", relay.addr().port()),
        BURST.to_string(),
        PUBLISH_AFTER_MS.to_string(),
    ];
    let (_publisher, mut published) = spawn(publisher, &argv, &format!("{arm} publisher"));
    wait_for_line(
        &mut published,
        "open\n",
        Duration::from_secs(15),
        &format!("{arm} publisher"),
    );
    // The subscriber's declaration reaches the publisher before the stall, which stops only the
    // publisher's bytes.
    std::thread::sleep(Duration::from_secs(1));
    stalled.store(true, Ordering::Release);
    std::thread::sleep(STALL);
    stalled.store(false, Ordering::Release);
    wait_for_line(
        &mut published,
        "published ",
        Duration::from_secs(120),
        &format!("{arm} publisher"),
    );
    // The burst has reached the subscriber once its count stops moving.
    let mut delivered = last_count(&mut counted);
    let mut still_since = Instant::now();
    let deadline = Instant::now() + Duration::from_secs(60);
    while Instant::now() < deadline && still_since.elapsed() < Duration::from_millis(1500) {
        std::thread::sleep(Duration::from_millis(100));
        let now = last_count(&mut counted);
        if now != delivered {
            delivered = now;
            still_since = Instant::now();
        }
    }
    Run {
        delivered,
        evidence: read_captured(&mut published),
    }
}

/// Each wz arm drops a best-effort put that blocks as its original does: under the pico interface
/// the burst waits out the stall and reaches the subscriber whole, under zenoh-c's the puts that
/// find no room are dropped. Turned red by a session whose `droppable` policy is read otherwise
/// than its value says (`Droppable::drops`), or a send that judges a put by another rule.
// wz-proves: none -- grades a stalled burst's delivery of both wz interfaces against both originals
#[test]
#[ignore = "cc-compiles a publisher against both pico and both zenoh-c libraries and stalls its \
            burst to a real zenoh-c subscriber; run by run-ci Layer C1cc"]
fn a_best_effort_put_that_blocks_is_dropped_as_its_original_drops_it_on_wz_and_on_the_original() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (zc_include, _libdir, _examples) = zenoh_c_oracle();
    let zc_libdir = zenoh_c_shared_library()
        .parent()
        .expect("libzenohc.so has a parent")
        .to_path_buf();
    let pico_lib = wz_capi_pico_cdylib();
    let pico_wz_libdir = pico_lib.parent().expect("cdylib has a parent");
    let capi_c_lib = wz_capi_c_cdylib();
    let capi_c_libdir = capi_c_lib.parent().expect("cdylib has a parent");
    let subscriber = compile_zenoh_c(
        "drop_subscriber",
        SUBSCRIBER_SRC,
        dir.path(),
        &zc_include,
        &zc_libdir,
        "zenohc",
    );
    let pico_reference = compile_pico(
        dir.path(),
        &zenoh_pico_library_dir(),
        "zenohpico",
        "reference",
    );
    let pico_wz = compile_pico(dir.path(), pico_wz_libdir, "wz_capi_pico", "wz");
    let zc_reference = compile_zenoh_c(
        "drop_publisher_reference",
        ZENOH_C_PUB_SRC,
        dir.path(),
        &zc_include,
        &zc_libdir,
        "zenohc",
    );
    let zc_wz = compile_zenoh_c(
        "drop_publisher_wz",
        ZENOH_C_PUB_SRC,
        dir.path(),
        &zc_include,
        capi_c_libdir,
        "wz_capi_c",
    );

    let pico = run_arm(&pico_reference, &subscriber, "zenoh-pico");
    let zenoh_c = run_arm(&zc_reference, &subscriber, "zenoh-c");
    assert_ne!(
        pico.delivered == BURST,
        zenoh_c.delivered == BURST,
        "the two originals delivered the stalled burst alike ({} and {} of {BURST}), so this row \
         tells nothing apart:\n--- zenoh-pico ---\n{}\n--- zenoh-c ---\n{}",
        pico.delivered,
        zenoh_c.delivered,
        pico.evidence,
        zenoh_c.evidence
    );
    let wz_pico = run_arm(&pico_wz, &subscriber, "wz pico");
    assert_eq!(
        wz_pico.delivered == BURST,
        pico.delivered == BURST,
        "wz under the pico interface delivered {} of {BURST}, zenoh-pico {}:\n{}",
        wz_pico.delivered,
        pico.delivered,
        wz_pico.evidence
    );
    let wz_zenoh_c = run_arm(&zc_wz, &subscriber, "wz zenoh-c");
    assert_eq!(
        wz_zenoh_c.delivered == BURST,
        zenoh_c.delivered == BURST,
        "wz under the zenoh-c interface delivered {} of {BURST}, zenoh-c {}:\n{}",
        wz_zenoh_c.delivered,
        zenoh_c.delivered,
        wz_zenoh_c.evidence
    );
}
