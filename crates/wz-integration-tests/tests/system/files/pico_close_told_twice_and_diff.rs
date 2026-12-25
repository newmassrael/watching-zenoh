// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the peer of a program's session reads of the program's `z_close` over TCP, on wz's pico ABI
//! and on the real `libzenohpico.so`: the program opens as a client, closes, and says nothing in
//! between. The cell `z_close 0 scene-told-peer` holds each library to its own.

use std::net::TcpListener;
use std::path::Path;
use std::process::{Command, Stdio};

use wz_codecs::wire_const::T_MID_CLOSE;
use wz_host_test_support::stall::until;
use wz_integration_tests::common::{
    wz_capi_pico_cdylib, zenoh_pico_library_dir, zenoh_pico_shared_library, ChildGuard,
};
use wz_integration_tests::two_libraries::{each_its_own, Answer, JudgedCell};

use super::one_dialled_peer::{printed, session_of};
use super::pico_close_unread_twice_and_diff::read_to_its_end;
use super::pico_node_lists_twice_and_diff::compiled;

/// The transport message id of a header, and the reason of a session its user closes.
const MESSAGE_ID: u8 = 0x1f;
const GENERIC: u8 = 0;

/// A client of `argv[1]` with no task of its own, so its session says nothing but what the calls do.
const PROGRAM: &str = r#"#include <stdio.h>
#include "zenoh-pico.h"

int main(int argc, char **argv) {
    if (argc < 2) { fprintf(stderr, "usage: program <endpoint>\n"); return 2; }
    z_owned_config_t config;
    z_config_default(&config);
    if (zp_config_insert(z_loan_mut(config), Z_CONFIG_MODE_KEY, "client") < 0) return 1;
    if (zp_config_insert(z_loan_mut(config), Z_CONFIG_CONNECT_KEY, argv[1]) < 0) return 1;
    z_open_options_t options;
    z_open_options_default(&options);
    options.auto_start_read_task = false;
    options.auto_start_lease_task = false;
    z_owned_session_t session;
    z_result_t rc = z_open(&session, z_move(config), &options);
    if (rc < 0) { printf("open=%d\n", (int)rc); return 1; }
    rc = z_close(z_loan_mut(session), NULL);
    printf("close=%d\n", (int)rc);
    z_drop(z_move(session));
    return rc < 0;
}
"#;

/// What the last message of the session's stream told the peer.
#[derive(Debug, PartialEq)]
enum Told {
    /// A Close of this reason, and then the end of the stream.
    AClose(u8),
    /// The end of the stream alone.
    TheEndAlone,
}

/// What this test reads, as the peer `program` dials, from the handshake to the end of the stream.
fn told(program: &Path) -> Told {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a listener of the kernel's port");
    let address = listener.local_addr().expect("the port the kernel chose");
    let child = Command::new(program)
        .arg(format!("tcp/{address}"))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap_or_else(|why| panic!("{} did not run: {why}", program.display()));
    let mut program = ChildGuard::wrap("the closing program", child);
    let opened = session_of(program.child_mut(), &listener);
    let mut link = opened.unwrap_or_else(|status| {
        panic!(
            "the program ended ({status}) and never dialled:\n{}",
            printed(program.child_mut())
        )
    });
    let stream = read_to_its_end(&mut link);
    drop(link);
    let status = until("the program's end", || {
        program
            .child_mut()
            .try_wait()
            .expect("the program is this test's child")
    });
    let said = printed(program.child_mut());
    assert!(status.success(), "the program failed ({status}):\n{said}");
    assert_eq!(said, "close=0\n");

    let mut last: Option<&[u8]> = None;
    let mut rest = &stream[..];
    while let [low, high, tail @ ..] = rest {
        let length = usize::from(u16::from_le_bytes([*low, *high]));
        assert!(length <= tail.len(), "a batch cut short: {stream:02x?}");
        let (batch, after) = tail.split_at(length);
        last = Some(batch);
        rest = after;
    }
    assert!(rest.is_empty(), "a length cut short: {stream:02x?}");
    match last {
        Some([header, reason, ..]) if header & MESSAGE_ID == T_MID_CLOSE => Told::AClose(*reason),
        _ => Told::TheEndAlone,
    }
}

/// `z_close` tells the peer of its link with a Close of reason generic on wz, as zenoh's close
/// tells every link, and leaves zenoh-pico's peer the end of the stream alone. Turned red by a wz
/// session that says nothing of its close unless asked (`TxQueueConf::pico_of_snapshot`).
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "links the CMake-built libzenohpico.so oracle; run by run-ci Layer E, \
            whose ignored-test sweep carries no --skip token this file matches"]
fn a_close_is_told_to_the_peer_by_wz_alone() {
    let reference = zenoh_pico_shared_library();
    assert!(
        reference.is_file(),
        "the reference libzenohpico.so vanished between resolution and use"
    );
    let dir = tempfile::tempdir().expect("tempdir for the compiled programs");
    let cdylib = wz_capi_pico_cdylib();
    let wz_libdir = cdylib.parent().expect("cdylib has a parent");
    let on_wz = compiled(dir.path(), wz_libdir, "wz_capi_pico", PROGRAM);
    let on_pico = compiled(dir.path(), &zenoh_pico_library_dir(), "zenohpico", PROGRAM);

    each_its_own(
        &[JudgedCell::named("z_close 0 scene-told-peer")],
        Answer {
            said: told(&on_pico),
            own: Told::TheEndAlone,
        },
        Answer {
            said: told(&on_wz),
            own: Told::AClose(GENERIC),
        },
    );
}
