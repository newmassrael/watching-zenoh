// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a peer hears of a program's last puts when the program closes its session with something of
//! the peer's still unread, on wz's pico ABI and on the real `libzenohpico.so`.
//!
//! A TCP stack resets a connection that is let go of with input unread, and the reset throws away
//! what it had not yet delivered. zenoh-pico's close lets go at once, so the peer's stream is cut
//! short; wz's hands the peer what the program put before it lets go. The cell
//! `z_close 0 scene-peer-unread` holds each library to its own.
//!
//! The scene stands on events. The program starts no read task, and closes once this test says so:
//! after its puts, and after a KeepAlive of the peer's, which the program's host has acknowledged and
//! the program has not read. The puts are more than the peer's window takes, so the last of them is
//! still the program's host's to deliver at the close. When the peer begins to read is the one difference between the two runs:
//! zenoh-pico's `z_close` waits for no peer, so its peer reads once it returned, past any race with
//! the reset; wz's waits for its peer, so its peer reads as soon as the program says it closes. The one
//! clock is wz's own: its close waits for its peer no longer than its linger, ten seconds.

use std::fs::File;
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::fd::AsRawFd;
use std::path::Path;
use std::process::{Command, Stdio};

use wz_host_test_support::stall::until;
use wz_integration_tests::common::{
    read_captured, wz_capi_pico_cdylib, zenoh_pico_library_dir, zenoh_pico_shared_library,
    ChildGuard,
};
use wz_integration_tests::two_libraries::{each_its_own, Answer, JudgedCell};
use wz_session_wire_fixtures::{FLAG_T_OPEN_A, T_MID_KEEP_ALIVE, T_MID_OPEN};

use super::pico_scripted_peer::{compiled, send, session_of};

/// The payload of the program's last put, which no other byte of its stream spells.
const LAST: &str = "the last put before the close";

/// The peer's receive buffer, which the kernel doubles: a small part of what the program puts.
const PEER_RECEIVES: usize = 4096;

/// What the program says once its puts returned, as it calls `z_close`, and once that returned.
const PUT: &str = "put\n";
const CLOSING: &str = "closing\n";
const CLOSED: &str = "closed rc=0\n";

/// 128 puts of 512 bytes and the last one, then the close once a line of the input came, in a session
/// that reads nothing.
const PROGRAM: &str = r#"#include <stdio.h>
#include <string.h>
#include "zenoh-pico.h"

static int put(const z_loaned_session_t *session, z_owned_bytes_t *payload) {
    z_view_keyexpr_t key;
    z_view_keyexpr_from_str(&key, "demo/close/unread");
    z_put_options_t options;
    z_put_options_default(&options);
    options.congestion_control = Z_CONGESTION_CONTROL_BLOCK;
    return (int)z_put(session, z_loan(key), z_move(*payload), &options);
}

int main(int argc, char **argv) {
    setvbuf(stdout, NULL, _IONBF, 0);
    if (argc < 3) { fprintf(stderr, "usage: program <endpoint> <last payload>\n"); return 2; }

    z_owned_config_t config;
    z_config_default(&config);
    if (zp_config_insert(z_loan_mut(config), Z_CONFIG_MODE_KEY, "client") < 0) return 1;
    if (zp_config_insert(z_loan_mut(config), Z_CONFIG_CONNECT_KEY, argv[1]) < 0) return 1;
    z_open_options_t open_options;
    z_open_options_default(&open_options);
    open_options.auto_start_read_task = false;
    open_options.auto_start_lease_task = false;
    z_owned_session_t session;
    z_result_t rc = z_open(&session, z_move(config), &open_options);
    if (rc < 0) { printf("open=%d\n", (int)rc); return 1; }

    uint8_t filler[512];
    memset(filler, '.', sizeof(filler));
    for (int i = 0; i < 128; i++) {
        z_owned_bytes_t payload;
        if (z_bytes_copy_from_buf(&payload, filler, sizeof(filler)) < 0) return 1;
        int put_rc = put(z_loan(session), &payload);
        if (put_rc < 0) { printf("put %d=%d\n", i, put_rc); return 1; }
    }
    z_owned_bytes_t last;
    if (z_bytes_copy_from_str(&last, argv[2]) < 0) return 1;
    int last_rc = put(z_loan(session), &last);
    if (last_rc < 0) { printf("last put=%d\n", last_rc); return 1; }

    printf("put\n");
    if (getchar() != '\n') return 1;
    printf("closing\n");
    rc = z_close(z_loan_mut(session), NULL);
    printf("closed rc=%d\n", (int)rc);
    z_drop(z_move(session));
    return 0;
}
"#;

/// What the peer heard of the program's puts by the end of its stream.
#[derive(Debug, PartialEq)]
enum Heard {
    /// The last put, behind every other.
    TheLastPut,
    /// Some of the puts, and not the last.
    AStreamCutShort,
}

/// An OpenAck whose lease is ten seconds, in milliseconds, and whose first number is 0.
const OPEN_ACK: [u8; 4] = [FLAG_T_OPEN_A | T_MID_OPEN, 0x90, 0x4e, 0x00];

/// How many bytes written to `link` the program's host has not acknowledged.
fn unacknowledged(link: &TcpStream) -> libc::c_int {
    let mut queued: libc::c_int = 0;
    // SAFETY: the descriptor is the link's, open while the link is borrowed, and the ioctl writes
    // one int into the place it is given.
    let rc = unsafe { libc::ioctl(link.as_raw_fd(), libc::TIOCOUTQ, &mut queued as *mut _) };
    assert_eq!(rc, 0, "TIOCOUTQ: {}", std::io::Error::last_os_error());
    queued
}

/// All that is left of the stream of `link`, up to its end or its reset.
fn read_to_its_end(link: &mut TcpStream) -> Vec<u8> {
    link.set_nonblocking(true).expect("a link that is asked");
    let mut stream = Vec::new();
    let mut some = [0; 1024];
    until("the end of the program's stream", || {
        match link.read(&mut some) {
            Ok(0) => true,
            Ok(n) => {
                stream.extend_from_slice(&some[..n]);
                false
            }
            Err(why) if why.kind() == ErrorKind::ConnectionReset => true,
            Err(why) if why.kind() == ErrorKind::WouldBlock => false,
            Err(why) => panic!("the program's stream does not read: {why}"),
        }
    });
    stream
}

/// Wait for the program to print `line`; one that ends without it fails here with what it said.
fn says(program: &mut ChildGuard, capture: &mut File, line: &str) {
    until(format!("the program's {line:?}, or its end"), || {
        // Asked before its words are read: what an ended program printed is all there.
        let ended = program
            .child_mut()
            .try_wait()
            .expect("the program is this test's child");
        let said = read_captured(capture);
        let came = said.contains(line);
        assert!(
            came || ended.is_none(),
            "the program ended ({ended:?}) and never said {line:?}:\n{said}"
        );
        came
    });
}

/// What this test hears as the peer of `program`, reading from when the program says `from`.
fn heard(program: &Path, from: &str) -> Heard {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a listener of the kernel's port");
    // Before the dial: a connection takes its window from the listener's buffer.
    socket2::SockRef::from(&listener)
        .set_recv_buffer_size(PEER_RECEIVES)
        .expect("a small receive buffer");
    let address = listener.local_addr().expect("the port the kernel chose");
    let mut capture = tempfile::tempfile().expect("the program's capture");
    let child = Command::new(program)
        .args([&format!("tcp/{address}"), LAST])
        .stdin(Stdio::piped())
        .stdout(capture.try_clone().expect("a second handle of the capture"))
        .spawn()
        .unwrap_or_else(|why| panic!("{} did not run: {why}", program.display()));
    let mut program = ChildGuard::wrap("the closing program", child);

    let opened = session_of(program.child_mut(), &listener, &OPEN_ACK);
    let mut link = opened.unwrap_or_else(|status| {
        panic!(
            "the program ended ({status}) and never dialled:\n{}",
            read_captured(&mut capture)
        )
    });
    says(&mut program, &mut capture, PUT);
    send(&mut link, &[T_MID_KEEP_ALIVE]);
    until("the KeepAlive in the program's socket", || {
        unacknowledged(&link) == 0
    });
    let mut input = program
        .child_mut()
        .stdin
        .take()
        .expect("its input is piped");
    input
        .write_all(b"\n")
        .expect("the program is told to close");
    says(&mut program, &mut capture, from);
    let stream = read_to_its_end(&mut link);
    drop(link);
    says(&mut program, &mut capture, CLOSED);
    let status = until("the program's end", || {
        program
            .child_mut()
            .try_wait()
            .expect("the program is this test's child")
    });
    assert!(
        status.success(),
        "the program failed ({status}):\n{}",
        read_captured(&mut capture)
    );
    assert!(!stream.is_empty(), "the peer heard nothing of the puts");
    if stream
        .windows(LAST.len())
        .any(|bytes| bytes == LAST.as_bytes())
    {
        Heard::TheLastPut
    } else {
        Heard::AStreamCutShort
    }
}

/// A `z_close` with something of the peer's unread cuts the peer's stream short on zenoh-pico, which
/// lets go of its socket at once, and hands the peer the last put on wz. Turned red by a wz close
/// that lets go of a link before its peer has what the program put.
#[test]
#[ignore = "links the CMake-built libzenohpico.so oracle; run by run-ci Layer E, \
            whose ignored-test sweep carries no --skip token this file matches"]
fn a_close_with_the_peers_bytes_unread_loses_the_last_put_on_zenoh_pico_alone() {
    let reference = zenoh_pico_shared_library();
    assert!(
        reference.is_file(),
        "the reference libzenohpico.so vanished between resolution and use"
    );
    let dir = tempfile::tempdir().expect("tempdir for the compiled programs");
    let cdylib = wz_capi_pico_cdylib();
    let wz_libdir = cdylib.parent().expect("cdylib has a parent");
    let pico_libdir = zenoh_pico_library_dir();
    let name = "wz_pico_close_unread";
    let on_wz = compiled(dir.path(), name, PROGRAM, wz_libdir, "wz_capi_pico");
    let on_pico = compiled(dir.path(), name, PROGRAM, &pico_libdir, "zenohpico");

    each_its_own(
        &[JudgedCell::named("z_close 0 scene-peer-unread")],
        Answer {
            said: heard(&on_pico, CLOSED),
            own: Heard::AStreamCutShort,
        },
        Answer {
            said: heard(&on_wz, CLOSING),
            own: Heard::TheLastPut,
        },
    );
}
