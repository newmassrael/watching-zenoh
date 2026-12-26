// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What becomes of the puts of a peer whose link has no room, where each states that it is not to be
//! dropped for congestion, on wz's pico ABI and on the real `libzenohpico.so`.
//!
//! One C program per library opens a session of mode peer to this test, which answers the handshake
//! and then reads nothing. The puts are more than the kernel's buffers of the two ends of a loopback
//! connection take. zenoh-pico's never wait, so this test reads once they have all returned; wz's
//! wait for the link, so it reads once the program says that one does, within the time a put waits,
//! past which the session gives its link up: a third of the ten seconds of zenoh-pico's lease.

use std::io::{ErrorKind, Read as _};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::{Command, Stdio};

use wz_host_test_support::stall::until;
use wz_integration_tests::common::{
    read_captured, wz_capi_pico_cdylib, zenoh_pico_library_dir, zenoh_pico_shared_library,
    ChildGuard,
};
use wz_integration_tests::two_libraries::{each_its_own, Answer, JudgedCell};

use super::one_dialled_peer::session_of;
use super::pico_close_unread_twice_and_diff::says;
use super::pico_node_lists_twice_and_diff::compiled;

/// How many puts the program makes, of 512 bytes each: twenty megabytes, past the most the kernel
/// grows the buffers of one loopback connection to (`tcp_wmem` and `tcp_rmem`).
const PUTS: usize = 40_000;

/// The puts, each with its number between two `#`, beside a thread that says once the link takes no
/// more and the thread that puts sleeps. One taken asleep for another reason only starts the reading
/// early.
const PROGRAM: &str = r##"
#include <arpa/inet.h>
#include <poll.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include "zenoh-pico.h"

/* The socket of the session's link: the one whose other end is the port `port`. */
static int link_to(int port) {
    for (int fd = 0; fd < 1024; fd++) {
        struct sockaddr_in at;
        socklen_t size = sizeof(at);
        if (getpeername(fd, (struct sockaddr *)&at, &size) == 0 && at.sin_family == AF_INET &&
            ntohs(at.sin_port) == port) return fd;
    }
    return -1;
}

/* Whether the first thread, which puts, sleeps: the state in the process's own line. */
static int putting_sleeps(void) {
    char line[512];
    FILE *stat = fopen("/proc/self/stat", "r");
    if (stat == NULL) return 0;
    size_t read = fread(line, 1, sizeof(line) - 1, stat);
    fclose(stat);
    line[read] = 0;
    char *name_end = strrchr(line, ')');
    return name_end != NULL && name_end[1] == ' ' && name_end[2] == 'S';
}

static void *watch(void *link) {
    struct pollfd room = {.fd = *(int *)link, .events = POLLOUT};
    while (poll(&room, 1, 0) != 0 || !putting_sleeps()) z_sleep_ms(1);
    printf("full\n");
    return NULL;
}

int main(int argc, char **argv) {
    if (argc < 3) return 2;
    setvbuf(stdout, NULL, _IONBF, 0);
    int puts_to_make = atoi(argv[2]);
    z_owned_config_t config;
    z_config_default(&config);
    zp_config_insert(z_config_loan_mut(&config), Z_CONFIG_MODE_KEY, "peer");
    zp_config_insert(z_config_loan_mut(&config), Z_CONFIG_CONNECT_KEY, argv[1]);
    z_owned_session_t session;
    if (z_open(&session, z_config_move(&config), NULL) != Z_OK) return 1;
    z_view_keyexpr_t key;
    z_view_keyexpr_from_str(&key, "demo/full");
    int link = link_to(atoi(strrchr(argv[1], ':') + 1));
    pthread_t watcher;
    if (link < 0 || pthread_create(&watcher, NULL, watch, &link) != 0) return 1;
    int refused = 0;
    for (int i = 0; i < puts_to_make; i++) {
        char payload[513];
        memset(payload, '.', sizeof(payload));
        snprintf(payload, sizeof(payload), "#%08d#", i);
        payload[10] = '.';
        z_owned_bytes_t bytes;
        if (z_bytes_copy_from_buf(&bytes, (const uint8_t *)payload, 512) != Z_OK) return 1;
        z_put_options_t options;
        z_put_options_default(&options);
        options.congestion_control = Z_CONGESTION_CONTROL_BLOCK;
        if (z_put(z_session_loan(&session), z_view_keyexpr_loan(&key), z_bytes_move(&bytes), &options) != Z_OK) refused++;
    }
    printf("refused=%d;\n", refused);
    z_session_drop(z_session_move(&session));
    return 0;
}
"##;

/// What the program says once its puts have all returned.
const RETURNED: &str = "refused=";
/// What it says once a put waits for the link.
const FULL: &str = "full";

/// What the puts answered, and what reached the peer of them.
#[derive(Debug, PartialEq)]
struct Puts {
    /// How many the program was refused.
    refused: usize,
    /// Whether the peer heard each of them, in the order they were made.
    every_one_heard: bool,
}

/// When the peer starts to read.
#[derive(Clone, Copy, PartialEq)]
enum Reads {
    /// Once every put returned.
    OnceReturned,
    /// Once a put waits for the link, with some still to return.
    OnceFull,
}

/// The numbers between two `#` in `stream`, in its order.
fn numbers(stream: &[u8]) -> Vec<usize> {
    stream
        .windows(10)
        .filter(|at| at[0] == b'#' && at[9] == b'#')
        .filter_map(|at| std::str::from_utf8(&at[1..9]).ok()?.parse().ok())
        .collect()
}

/// All that is left of the stream of `link`, up to its end or its reset, read as fast as it comes: a
/// peer that reads slowly keeps a put waiting past its time.
fn rest_of(link: &mut TcpStream) -> Vec<u8> {
    let mut stream = Vec::new();
    match link.read_to_end(&mut stream) {
        Ok(_) => {}
        Err(why) if why.kind() == ErrorKind::ConnectionReset => {}
        Err(why) => panic!("the program's stream does not read: {why}"),
    }
    stream
}

/// What the program at `exe` was answered, and what its peer, which reads as `reads` says, heard.
fn heard(exe: &Path, reads: Reads) -> Puts {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a listener of the kernel's port");
    let address = listener.local_addr().expect("the port the kernel chose");
    let mut capture = tempfile::tempfile().expect("the program's capture");
    let child = Command::new(exe)
        .args([format!("tcp/{address}"), PUTS.to_string()])
        .stdin(Stdio::null())
        .stdout(capture.try_clone().expect("a second handle of the capture"))
        .spawn()
        .unwrap_or_else(|why| panic!("{} did not run: {why}", exe.display()));
    let mut program = ChildGuard::wrap("the program that puts", child);
    let mut link = session_of(program.child_mut(), &listener).unwrap_or_else(|status| {
        panic!(
            "the program ended ({status}) and never dialled:\n{}",
            read_captured(&mut capture)
        )
    });

    match reads {
        Reads::OnceReturned => says(&mut program, &mut capture, RETURNED),
        Reads::OnceFull => {
            says(&mut program, &mut capture, FULL);
            let said = read_captured(&mut capture);
            assert!(
                !said.contains(RETURNED),
                "every put returned with nothing read, so none waited for the link:\n{said}"
            );
        }
    }
    let numbers = numbers(&rest_of(&mut link));
    drop(link);
    let status = until("the program's end", || {
        program
            .child_mut()
            .try_wait()
            .expect("the program is this test's child")
    });
    let said = read_captured(&mut capture);
    assert!(status.success(), "the program failed ({status}):\n{said}");
    let refused = said
        .split_once(RETURNED)
        .and_then(|(_, count)| count.split_once(';'))
        .unwrap_or_else(|| panic!("the program says no count:\n{said}"))
        .0;
    eprintln!(
        "{}: {} of {PUTS} puts heard, {refused} refused",
        exe.display(),
        numbers.len()
    );
    Puts {
        refused: refused.parse().expect("a count"),
        every_one_heard: numbers.iter().copied().eq(0..PUTS),
    }
}

/// A put that is not to be dropped for congestion reaches the peer of a session of mode peer on wz,
/// which waits for the link; zenoh-pico loses it where the link has no room and answers it as sent.
/// Turned red by a wz that lets such a put go or answers one it sent as refused, and by a zenoh-pico
/// that reads what a peer's link answered it.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "links the CMake-built libzenohpico.so oracle; run by run-ci Layer E, \
            whose ignored-test sweep carries no --skip token this file matches"]
fn a_blocking_put_on_a_peers_full_link_is_lost_on_zenoh_pico_alone() {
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
        &[JudgedCell::named("z_put 0 scene-peer-full-link")],
        Answer {
            said: heard(&on_pico, Reads::OnceReturned),
            own: Puts {
                refused: 0,
                every_one_heard: false,
            },
        },
        Answer {
            said: heard(&on_wz, Reads::OnceFull),
            own: Puts {
                refused: 0,
                every_one_heard: true,
            },
        },
    );
}
