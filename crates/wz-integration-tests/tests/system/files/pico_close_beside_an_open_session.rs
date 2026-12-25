// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What `z_close` does in a program of one thread that has another session open, on the
//! single-threaded build of wz's pico ABI: it hands the program its thread back while its peer has
//! not ended the link, and the link stands, read by the other session, until the peer did.
//!
//! The peer may be the program's own other session, which runs nothing until the close returned, so
//! a close that waits for it holds the program until its linger ran out and then lets go of the link.
//! Here the peer is this test, which ends its side only once the program said it closed: a program
//! that says so with its link standing waited for neither. The scene stands on events, and no clock
//! is read.

use std::fs::File;
use std::io::Write;
use std::net::TcpListener;
use std::process::{Command, Stdio};

use wz_host_test_support::stall::until;
use wz_integration_tests::common::{
    compile_pico_program, read_captured, ChildGuard, PicoHeaderArm,
};
use wz_session_wire_fixtures::T_MID_KEEP_ALIVE;

use super::one_dialled_peer::{send, session_of};
use super::pico_close_unread_twice_and_diff::{read_to_its_end, says, unacknowledged};

/// The payload of the program's put, which no other byte of its stream spells.
const LAST: &str = "the last put before the close";

/// What the program says once the first session closed, and once the second did.
const FIRST: &str = "first closed rc=0\n";
const SECOND: &str = "second closed rc=0\n";

/// Two clients of the endpoint given: the second puts once and is closed and dropped first, the
/// other is stepped and closed once a line of the input came.
const PROGRAM: &str = r#"#include <stdio.h>
#include "zenoh-pico.h"

static int opened(z_owned_session_t *session, const char *endpoint) {
    z_owned_config_t config;
    z_config_default(&config);
    if (zp_config_insert(z_loan_mut(config), Z_CONFIG_MODE_KEY, "client") < 0) return 0;
    if (zp_config_insert(z_loan_mut(config), Z_CONFIG_CONNECT_KEY, endpoint) < 0) return 0;
    z_result_t rc = z_open(session, z_move(config), NULL);
    if (rc < 0) printf("open=%d\n", (int)rc);
    return rc >= 0;
}

int main(int argc, char **argv) {
    setvbuf(stdout, NULL, _IONBF, 0);
    if (argc < 3) { fprintf(stderr, "usage: program <endpoint> <last payload>\n"); return 2; }

    z_owned_session_t other, first;
    if (!opened(&other, argv[1]) || !opened(&first, argv[1])) return 1;

    z_view_keyexpr_t key;
    z_view_keyexpr_from_str(&key, "demo/close/beside");
    z_owned_bytes_t last;
    if (z_bytes_copy_from_str(&last, argv[2]) < 0) return 1;
    z_result_t rc = z_put(z_loan(first), z_loan(key), z_move(last), NULL);
    if (rc < 0) { printf("put=%d\n", (int)rc); return 1; }
    rc = z_close(z_loan_mut(first), NULL);
    z_drop(z_move(first));
    printf("first closed rc=%d\n", (int)rc);

    if (getchar() != '\n') return 1;
    zp_spin_once(z_loan(other));
    rc = z_close(z_loan_mut(other), NULL);
    z_drop(z_move(other));
    printf("second closed rc=%d\n", (int)rc);
    return 0;
}
"#;

/// The first of two sessions to close returns while its peer holds its side of the link, whose
/// bytes the link still takes after it, and the peer hears the put sent before the close. Turned
/// red by a close that waits for its peer beside an open session, which lets go of the link before
/// it returns, so the peer's bytes are answered with a reset; and by one that lets go at once.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "links the single-threaded wz-capi-pico cdylib of its fixture; run by run-ci Layer E, \
            whose ignored-test sweep carries no --skip token this file matches"]
fn the_first_of_two_sessions_closes_while_its_peer_holds_the_link() {
    let arm = PicoHeaderArm::SingleThreaded;
    let cdylib = arm.wz_cdylib();
    let libdir = cdylib.parent().expect("the cdylib has a parent");
    let dir = tempfile::tempdir().expect("tempdir for the compiled program");
    let source = dir.path().join("wz_pico_close_beside.c");
    std::fs::write(&source, PROGRAM).expect("write the program");
    let program = compile_pico_program(
        &source,
        &[],
        &[],
        dir.path(),
        &arm.include_dirs(),
        libdir,
        "wz_capi_pico",
    )
    .unwrap_or_else(|diag| panic!("the program does not build:\n{diag}"));

    let listener = TcpListener::bind("127.0.0.1:0").expect("a listener of the kernel's port");
    let address = listener.local_addr().expect("the port the kernel chose");
    let mut capture: File = tempfile::tempfile().expect("the program's capture");
    let child = Command::new(&program)
        .args([&format!("tcp/{address}"), LAST])
        .stdin(Stdio::piped())
        .stdout(capture.try_clone().expect("a second handle of the capture"))
        .spawn()
        .unwrap_or_else(|why| panic!("{} did not run: {why}", program.display()));
    let mut program = ChildGuard::wrap("the program of two sessions", child);
    let mut opened = || {
        session_of(program.child_mut(), &listener).unwrap_or_else(|status| {
            panic!(
                "the program ended ({status}) and never dialled:\n{}",
                read_captured(&mut capture)
            )
        })
    };
    let other = opened();
    let mut link = opened();

    says(&mut program, &mut capture, FIRST);
    send(&mut link, &[T_MID_KEEP_ALIVE]);
    until("an answer to the KeepAlive", || unacknowledged(&link) == 0);
    let refused = link.take_error().expect("the link's own error is read");
    assert!(
        refused.is_none(),
        "the program let go of the link its peer holds: {refused:?}"
    );
    let stream = read_to_its_end(&mut link);
    assert!(
        stream
            .windows(LAST.len())
            .any(|bytes| bytes == LAST.as_bytes()),
        "the peer did not hear the put before the close"
    );
    drop((link, other));

    let mut input = program
        .child_mut()
        .stdin
        .take()
        .expect("its input is piped");
    input
        .write_all(b"\n")
        .expect("the program is told to go on");
    says(&mut program, &mut capture, SECOND);
    let status = until("the program's end", || {
        program
            .child_mut()
            .try_wait()
            .expect("the program is this test's child")
    });
    assert!(status.success(), "the program failed ({status})");
}
