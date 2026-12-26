// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Whether a session dials again the endpoint of a link it lost, on wz's pico ABI and on the real
//! `libzenohpico.so`, with nothing stated but its mode.
//!
//! This test is the one endpoint the program dials. It lets go of the link once the session is up
//! and looks at its listener for another dial. A peer is given three of zenoh-pico's reopen periods
//! after it has told the program that the transport ended, and neither library's dials in them: the cell
//! `z_open 0 scene-lost-link-of-a-peer`. A client dials again on both. This test then answers that
//! dial with a Close, as a node that is going down does, and gives the client the same three
//! periods: wz's dials once more, and zenoh-pico's gives its session's link up for good, the cell
//! `z_open 0 scene-redial-refused`.

use std::fs::File;
use std::io::Write as _;
use std::net::TcpListener;
use std::path::Path;
use std::process::{Command, Stdio};

use wz_codecs::wire_const::{FLAG_T_CLOSE_S, T_MID_CLOSE};
use wz_integration_tests::common::{
    wz_capi_pico_cdylib, zenoh_pico_library_dir, zenoh_pico_shared_library, ChildGuard,
};
use wz_integration_tests::two_libraries::{each_its_own, Answer, JudgedCell};

use super::one_dialled_peer::{answer, dial_of, dialled, session_of};
use super::pico_close_unread_twice_and_diff::says;
use super::pico_node_lists_twice_and_diff::compiled;

/// A session of the mode and to the endpoint the command line gives. A peer waits for the event that
/// its transport ended, a client for a line of its input. Either then waits three of zenoh-pico's
/// reopen periods, of a second each
/// (`vendor/zenoh-pico/src/net/session.c` @ `return _z_fut_fn_result_wake_up_after(1000);`).
const PROGRAM: &str = r#"#include <stdatomic.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>
#include "zenoh-pico.h"

static atomic_int ended;

static void on_event(z_loaned_transport_event_t *event, void *context) {
    (void)context;
    if (z_transport_event_kind(event) == Z_SAMPLE_KIND_DELETE) atomic_store(&ended, 1);
}

int main(int argc, char **argv) {
    setvbuf(stdout, NULL, _IONBF, 0);
    if (argc < 3) { fprintf(stderr, "usage: program <mode> <endpoint>\n"); return 2; }

    z_owned_config_t config;
    z_config_default(&config);
    if (zp_config_insert(z_loan_mut(config), Z_CONFIG_MODE_KEY, argv[1]) < 0) return 1;
    if (zp_config_insert(z_loan_mut(config), Z_CONFIG_CONNECT_KEY, argv[2]) < 0) return 1;
    z_owned_session_t session;
    z_result_t rc = z_open(&session, z_move(config), NULL);
    if (rc < 0) { printf("open=%d\n", (int)rc); return 1; }
    z_owned_closure_transport_event_t callback;
    z_closure_transport_event(&callback, on_event, NULL, NULL);
    rc = z_declare_background_transport_events_listener(z_loan(session), z_move(callback), NULL);
    if (rc < 0) { printf("listen=%d\n", (int)rc); return 1; }
    printf("open\n");

    if (strcmp(argv[1], "peer") == 0) {
        while (atomic_load(&ended) == 0) z_sleep_ms(10);
    } else if (getchar() != '\n') {
        return 1;
    }
    z_sleep_ms(3000);
    printf("waited\n");
    getchar();
    /* No drop: a close would seek the peer that left. */
    _exit(0);
}
"#;

/// The program of the library `name` in `libdir` in `mode`, dialling `listener`, and its output.
fn dialling(
    dir: &Path,
    (libdir, name): (&Path, &str),
    mode: &str,
    listener: &TcpListener,
) -> (ChildGuard, File) {
    let exe = compiled(dir, libdir, name, PROGRAM);
    let address = listener.local_addr().expect("the port the kernel chose");
    let capture = tempfile::tempfile().expect("the program's capture");
    let child = Command::new(&exe)
        .args([mode, &format!("tcp/{address}")])
        .env("LD_LIBRARY_PATH", libdir)
        .stdin(Stdio::piped())
        .stdout(capture.try_clone().expect("a second handle of the capture"))
        .spawn()
        .unwrap_or_else(|why| panic!("{} did not run: {why}", exe.display()));
    (ChildGuard::wrap("the program that dials", child), capture)
}

/// Whether the peer of `library` dials the endpoint of its lost link again.
fn a_peer_dials_again(dir: &Path, library: (&Path, &str)) -> bool {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a listener of the kernel's port");
    let (mut program, mut capture) = dialling(dir, library, "peer", &listener);
    let link = session_of(program.child_mut(), &listener)
        .unwrap_or_else(|status| panic!("the peer of {} never dialled ({status})", library.1));
    says(&mut program, &mut capture, "open\n");
    drop(link);
    says(&mut program, &mut capture, "waited\n");
    dialled(&listener).is_some()
}

/// Whether the client of `library`, which dials the endpoint of its lost link again, dials it once
/// more after that dial was answered with a Close.
fn a_client_dials_past_a_refusal(dir: &Path, library: (&Path, &str)) -> bool {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a listener of the kernel's port");
    let (mut program, mut capture) = dialling(dir, library, "client", &listener);
    let link = session_of(program.child_mut(), &listener)
        .unwrap_or_else(|status| panic!("the client of {} never dialled ({status})", library.1));
    says(&mut program, &mut capture, "open\n");
    drop(link);
    let mut link = dial_of(program.child_mut(), &listener)
        .unwrap_or_else(|status| panic!("{} never dialled again ({status})", library.1));
    answer(&mut link, &[T_MID_CLOSE | FLAG_T_CLOSE_S, 0]);
    drop(link);
    program
        .child_mut()
        .stdin
        .as_mut()
        .expect("its input is piped")
        .write_all(b"\n")
        .expect("the program is told to wait");
    says(&mut program, &mut capture, "waited\n");
    dialled(&listener).is_some()
}

/// A peer whose link is lost dials its endpoint no more on either library, and a client does. The
/// client whose dial after the loss is answered with a Close dials again on wz, as zenoh's does after
/// any failure, and never again on zenoh-pico. The CONTROL of the peer's silence is the client, whose
/// dial after a loss the same listener takes. Turned red by a wz peer that dials again by default, by
/// a zenoh-pico peer that does, and by a wz client that gives up on an answer.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "links the CMake-built libzenohpico.so oracle; run by run-ci Layer E, \
            whose ignored-test sweep carries no --skip token this file matches"]
fn a_lost_link_is_dialled_again_by_a_client_alone_and_past_a_refusal_on_wz_alone() {
    // Through the registered resolver, not a path join: Layer A4 reads a test's foreign class off
    // the resolver functions its call graph names.
    let reference = zenoh_pico_shared_library();
    assert!(
        reference.is_file(),
        "the reference libzenohpico.so vanished between resolution and use"
    );
    let dir = tempfile::tempdir().expect("tempdir for the compiled programs");
    let cdylib = wz_capi_pico_cdylib();
    let wz = (
        cdylib.parent().expect("cdylib has a parent"),
        "wz_capi_pico",
    );
    let pico_dir = zenoh_pico_library_dir();
    let pico = (&*pico_dir, "zenohpico");

    assert!(
        !a_peer_dials_again(dir.path(), pico),
        "zenoh-pico's peer dials the endpoint of a lost link again"
    );
    assert!(
        !a_peer_dials_again(dir.path(), wz),
        "wz's peer dials the endpoint of a lost link again with nothing stated"
    );
    each_its_own(
        &[JudgedCell::named("z_open 0 scene-redial-refused")],
        Answer {
            said: a_client_dials_past_a_refusal(dir.path(), pico),
            own: false,
        },
        Answer {
            said: a_client_dials_past_a_refusal(dir.path(), wz),
            own: true,
        },
    );
}
