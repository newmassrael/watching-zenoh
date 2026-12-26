// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a read hands a program that reads its session itself while several packets wait on its link,
//! on wz's pico ABI and on the real `libzenohpico.so`: a read of a single packet, the cell
//! `z_open 0 scene-single-read`, and one of all there is, the cell `z_open 0 scene-packets-together`.

use std::io::Write as _;
use std::net::TcpListener;
use std::path::Path;
use std::process::{Command, Stdio};

use wz_host_test_support::stall::until;
use wz_integration_tests::common::{
    zenoh_pico_library_dir, zenoh_pico_shared_library, ChildGuard, PicoHeaderArm,
};
use wz_integration_tests::two_libraries::{each_its_own, Answer, JudgedCell};
use wz_session_wire_fixtures::craft_frame_wire;

use super::one_dialled_peer::{printed, send, session_of};
use super::pico_link_timeout_twice_and_diff::compiled;

/// Opens the endpoint the command line gives, subscribes, and once a byte says that every packet is
/// in reads four times, a `single` packet or the `whole` of what is there as its second word
/// says, telling after each what it answered and how many samples the subscriber was handed.
const DRIVER: &str = r#"
#include <stdio.h>
#include <string.h>
#include <unistd.h>
#include <zenoh-pico.h>

#ifdef WZ_DRIVER_REFERENCE
static z_result_t drv_read(const z_loaned_session_t *s, bool single) { return _zp_read(_Z_RC_IN_VAL(s), single); }
#else
static z_result_t drv_read(const z_loaned_session_t *s, bool single) {
    zp_read_options_t options;
    zp_read_options_default(&options);
    options.single_read = single;
    return zp_read(s, &options);
}
#endif

static int heard;

static void on_sample(z_loaned_sample_t *sample, void *context) {
    (void)sample;
    (void)context;
    heard++;
}

int main(int argc, char **argv) {
    if (argc < 3) { fprintf(stderr, "usage: driver <endpoint> single|whole\n"); return 2; }
    bool single = strcmp(argv[2], "single") == 0;
    setvbuf(stdout, NULL, _IONBF, 0);
    z_owned_config_t cfg;
    z_config_default(&cfg);
    if (zp_config_insert(z_loan_mut(cfg), Z_CONFIG_MODE_KEY, "client") < 0) return 1;
    if (zp_config_insert(z_loan_mut(cfg), Z_CONFIG_CONNECT_KEY, argv[1]) < 0) return 1;
    z_owned_session_t s;
#if Z_FEATURE_MULTI_THREAD == 1
    z_open_options_t o;
    z_open_options_default(&o);
    o.auto_start_read_task = false;
    o.auto_start_lease_task = false;
    if (z_open(&s, z_move(cfg), &o) < 0) return 1;
#else
    if (z_open(&s, z_move(cfg), NULL) < 0) return 1;
#endif
    z_view_keyexpr_t key;
    z_view_keyexpr_from_str(&key, "a/b");
    z_owned_closure_sample_t callback;
    z_closure_sample(&callback, on_sample, NULL, NULL);
    z_owned_subscriber_t subscriber;
    if (z_declare_subscriber(z_loan(s), &subscriber, z_loan(key), z_move(callback), NULL) < 0) return 1;

    getchar();
    for (int i = 0; i < 4; i++) {
        z_result_t rc = drv_read(z_loan(s), single);
        printf("read=%d heard=%d\n", (int)rc, heard);
    }
    /* No drop: the peer holds its end to this program's, and a close waits for that end. */
    _exit(0);
}
"#;

/// The packets the peer has sent before the first read, each a put of four bytes on `a/b`, and the
/// reads the driver makes.
const PACKETS: u64 = 4;
const PUT: &[u8] = b"\x3D\x00\x03a/b\x01\x04next";

/// What `driver` says of its reads, `single` or `whole`, of the packets this test sends it as its one
/// peer, and how it ended if not well.
fn reads_of(driver: &Path, which: &str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a listener of the kernel's port");
    let address = listener.local_addr().expect("the port the kernel chose");
    let child = Command::new(driver)
        .args([&format!("tcp/{address}"), which])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap_or_else(|why| panic!("{} did not run: {why}", driver.display()));
    let mut program = ChildGuard::wrap("the reading program", child);
    let mut link = session_of(program.child_mut(), &listener)
        .unwrap_or_else(|status| panic!("the program ended ({status}) and never dialled"));
    for sn in 0..PACKETS {
        send(&mut link, &[&craft_frame_wire(sn, true), PUT].concat());
    }
    let stdin = program.child_mut().stdin.as_mut();
    stdin
        .expect("its input is piped")
        .write_all(b"\n")
        .expect("the program reads its input");
    let status = until("the program's end", || {
        let ended = program.child_mut().try_wait();
        ended.expect("the program is this test's child")
    });
    drop(link);
    let said = printed(program.child_mut());
    if status.success() {
        said
    } else {
        format!("{said}{status}\n")
    }
}

/// With four packets on the link, a read of a single one hands the program the next on wz. On
/// zenoh-pico it hands them otherwise: it handles a frame whose payload is a view of a function that
/// has returned, so what it does then is not one answer, and the row says only that it is not this
/// one. A read of all there is hands the program the four on wz, and on zenoh-pico the first alone,
/// the rest dropped with the buffer they came in. That first is the CONTROL: the packets were there,
/// and the subscriber hears them. Turned red by a wz whose single read hands two packets or none, and
/// by one whose read leaves a packet it was asked for.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "links the CMake-built libzenohpico.so oracle; run by run-ci Layer E, \
            whose ignored-test sweep carries no --skip token this file matches"]
fn a_read_hands_the_packets_asked_for_on_wz_alone() {
    // Through the registered resolver, not a path join: Layer A4 reads a test's foreign class off
    // the resolver functions its call graph names.
    let reference = zenoh_pico_shared_library();
    assert!(
        reference.is_file(),
        "the reference libzenohpico.so vanished between resolution and use"
    );
    let dir = tempfile::tempdir().expect("tempdir for the compiled drivers");
    let pico = compiled(
        dir.path(),
        "pico",
        DRIVER,
        PicoHeaderArm::MultiThreaded,
        &zenoh_pico_library_dir(),
        "zenohpico",
    );
    let arm = PicoHeaderArm::SingleThreaded;
    let cdylib = arm.wz_cdylib();
    let libdir = cdylib.parent().expect("the cdylib has a parent");
    let wz = compiled(dir.path(), "wz", DRIVER, arm, libdir, "wz_capi_pico");

    let in_turn = |driver: &Path| {
        let said = reads_of(driver, "single");
        eprintln!("{}, a packet a read:\n{said}", driver.display());
        said == "read=0 heard=1\nread=0 heard=2\nread=0 heard=3\nread=0 heard=4\n"
    };
    each_its_own(
        &[JudgedCell::named("z_open 0 scene-single-read")],
        Answer {
            said: in_turn(&pico),
            own: false,
        },
        Answer {
            said: in_turn(&wz),
            own: true,
        },
    );

    let nothing_more = |heard: u64| format!("read=3 heard={heard}\n").repeat(3);
    each_its_own(
        &[JudgedCell::named("z_open 0 scene-packets-together")],
        Answer {
            said: reads_of(&pico, "whole"),
            own: "read=0 heard=1\n".to_owned() + &nothing_more(1),
        },
        Answer {
            said: reads_of(&wz, "whole"),
            own: "read=0 heard=4\n".to_owned() + &nothing_more(4),
        },
    );
}
