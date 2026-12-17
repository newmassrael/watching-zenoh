// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! Whether a member leaving a multicast group tells the group with a Close, read off the group
//! of each original and of wz in that original's place. A peer joins a group on loopback, beacons
//! a while and closes; this test joins the group with a plain socket and records every datagram.
//! The pico member is compiled once against the real zenoh-pico and once against `wz-capi-pico`,
//! the zenoh-c one once against the real zenoh-c and once against `wz-capi-c`; each wz arm is held
//! to whether its original's group carried a Close. No count is written here: each original's
//! recording is the expected value.
//!
//! zenoh tells the group it leaves (`io/zenoh-transport/src/multicast/transport.rs` @
//! `pipeline.push_transport_message(msg, Priority::Background);`); zenoh-pico's close writes
//! nothing (`vendor/zenoh-pico/src/session/utils.c` @ `z_result_t _z_session_close(_z_session_t *zn) {`),
//! so the two originals' recordings differ, and a run where they do not grades nothing.
//!
//! ## The oracles are build products
//!
//! `libzenohpico.so` and the zenoh-c library are the `zenoh-pico` and `zenoh-c` test fixtures,
//! so the row belongs to Layer C1cc.

use std::net::{Ipv4Addr, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use wz_integration_tests::bounded::BoundedOutput as _;
use wz_integration_tests::common::{
    baked_library_dir, compile_zenoh_c_example, wz_capi_c_cdylib, wz_capi_pico_cdylib,
    zenoh_c_oracle, zenoh_c_shared_library, zenoh_pico_include_dirs, zenoh_pico_library_dir,
    PortReservation,
};
use wz_session_core::wire_const::T_MID_CLOSE;

/// The group the members join.
const GROUP: [u8; 4] = [224, 0, 0, 224];

/// The pico member: a peer that joins the group at `argv[1]`, beacons a while and closes.
const PICO_MEMBER_SRC: &str = r#"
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
        printf("member open failed\n");
        return 0;
    }
    printf("member open\n");
    z_sleep_ms(1500);
    z_drop(z_move(s));
    printf("member closed\n");
    return 0;
}
"#;

/// The zenoh-c member: the pico one's twin in zenoh-c's interface.
const ZENOH_C_MEMBER_SRC: &str = r#"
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
        printf("member open failed\n");
        return 0;
    }
    printf("member open\n");
    usleep(1500 * 1000);
    z_drop(z_move(s));
    printf("member closed\n");
    return 0;
}
"#;

/// Compile the pico member against upstream's headers, linked to `libname` in `libdir`.
fn compile_pico_member(out_dir: &Path, libdir: &Path, libname: &str, arm: &str) -> PathBuf {
    let src = out_dir.join(format!("pico_member_{arm}.c"));
    std::fs::write(&src, PICO_MEMBER_SRC).expect("write the pico member source");
    let exe = out_dir.join(format!("pico_member_{arm}"));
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
        "{arm}: the pico member failed to build against {libname}:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    exe
}

/// Compile the zenoh-c member as `name` into `out_dir`, linked to `link` in `libdir`.
fn compile_zenoh_c_member(
    name: &str,
    out_dir: &Path,
    include: &Path,
    libdir: &Path,
    link: &str,
) -> PathBuf {
    let src = out_dir.join(format!("src_{name}"));
    std::fs::create_dir_all(&src).expect("source dir");
    std::fs::write(src.join(format!("{name}.c")), ZENOH_C_MEMBER_SRC)
        .expect("write the zenoh-c source");
    let build = out_dir.join(format!("build_{name}"));
    std::fs::create_dir_all(&build).expect("build dir");
    compile_zenoh_c_example(name, &build, include, &src, libdir, link)
        .unwrap_or_else(|d| panic!("{name} does not link against {link}\n{d}"))
}

/// What one arm came to: how many Closes the group carried, and what the member printed, which
/// only a failure shows.
struct Arm {
    closes: usize,
    datagrams: usize,
    evidence: String,
}

/// One arm: `member` joins the group at `port` and leaves it while this test records the group.
fn run_arm(member: &Path, port: u16, arm: &str) -> Arm {
    let raw = socket2::Socket::new(
        socket2::Domain::IPV4,
        socket2::Type::DGRAM,
        Some(socket2::Protocol::UDP),
    )
    .expect("open a UDP socket");
    raw.set_reuse_address(true)
        .expect("SO_REUSEADDR, or the member keeps the group to itself");
    raw.bind(&std::net::SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, port).into())
        .expect("bind the group's port");
    let socket: UdpSocket = raw.into();
    socket
        .join_multicast_v4(&Ipv4Addr::from(GROUP), &Ipv4Addr::LOCALHOST)
        .expect("join the group on loopback");
    socket
        .set_read_timeout(Some(Duration::from_millis(100)))
        .expect("a read timeout, so the recorder can be stopped");
    let recorded = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
    let done = Arc::new(AtomicBool::new(false));
    let recorder = {
        let (recorded, done) = (Arc::clone(&recorded), Arc::clone(&done));
        std::thread::spawn(move || {
            let mut buf = [0u8; 65_535];
            while !done.load(Ordering::Acquire) {
                if let Ok((n, _)) = socket.recv_from(&mut buf) {
                    recorded
                        .lock()
                        .expect("the recording")
                        .push(buf[..n].to_vec());
                }
            }
        })
    };
    let group = Ipv4Addr::from(GROUP);
    let out = Command::new(member)
        .arg(format!("udp/{group}:{port}#iface=lo"))
        .output_bounded()
        .unwrap_or_else(|e| panic!("{arm}: failed to run the member: {e}"));
    // A Close leaves as the member closes; the recorder is given its time to read it.
    std::thread::sleep(Duration::from_millis(500));
    done.store(true, Ordering::Release);
    recorder.join().expect("the recorder ends");
    let evidence = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        evidence.contains("member closed"),
        "{arm}: the member did not open and close:\n{evidence}"
    );
    let recorded = recorded.lock().expect("the recording");
    let closes = recorded
        .iter()
        .filter(|datagram| {
            datagram
                .first()
                .is_some_and(|head| head & 0x1f == T_MID_CLOSE)
        })
        .count();
    Arm {
        closes,
        datagrams: recorded.len(),
        evidence,
    }
}

/// Each wz arm leaves its group as its original does: with no Close under the pico interface,
/// with one under zenoh-c's. Turned red by a group's stop that writes a Close whatever its
/// session's queue says (`GroupStep::begin`), or one that writes none.
// wz-proves: none -- grades a group's leave of both wz interfaces against both originals
#[test]
#[ignore = "cc-compiles a group member against both pico and both zenoh-c libraries and records \
            the group it leaves; run by run-ci Layer C1cc"]
fn a_member_leaves_its_group_as_its_original_does_on_wz_and_on_the_original() {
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
    let pico_reference = compile_pico_member(
        dir.path(),
        &zenoh_pico_library_dir(),
        "zenohpico",
        "reference",
    );
    let pico_wz = compile_pico_member(dir.path(), pico_wz_libdir, "wz_capi_pico", "wz");
    let zc_reference = compile_zenoh_c_member(
        "group_member_reference",
        dir.path(),
        &zc_include,
        &zc_libdir,
        "zenohc",
    );
    let zc_wz = compile_zenoh_c_member(
        "group_member_wz",
        dir.path(),
        &zc_include,
        capi_c_libdir,
        "wz_capi_c",
    );

    // One reservation, one port a run: a second `pick` on this thread would wait on this one.
    let reservation = PortReservation::pick();
    let port = reservation.port();
    let pico = run_arm(&pico_reference, port, "zenoh-pico");
    let zenoh_c = run_arm(&zc_reference, port, "zenoh-c");
    assert!(
        pico.datagrams > 0 && zenoh_c.datagrams > 0,
        "a member's beacons crossed the group in each original's run:\n--- zenoh-pico ---\n{}\n\
         --- zenoh-c ---\n{}",
        pico.evidence,
        zenoh_c.evidence
    );
    assert_ne!(
        pico.closes, zenoh_c.closes,
        "the two originals left their groups alike, so this row tells nothing apart"
    );
    let wz_pico = run_arm(&pico_wz, port, "wz pico");
    assert_eq!(
        wz_pico.closes, pico.closes,
        "wz under the pico interface left its group otherwise than zenoh-pico:\n{}",
        wz_pico.evidence
    );
    let wz_zenoh_c = run_arm(&zc_wz, port, "wz zenoh-c");
    assert_eq!(
        wz_zenoh_c.closes, zenoh_c.closes,
        "wz under the zenoh-c interface left its group otherwise than zenoh-c:\n{}",
        wz_zenoh_c.evidence
    );
}
