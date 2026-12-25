// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Which of a session's two node lists names the node it is linked to, on wz's pico ABI and on the
//! real `libzenohpico.so`.
//!
//! One program opens a session of the mode it is given to a peer and counts what
//! `z_info_routers_zid` and `z_info_peers_zid` hand of it. The peer is this test: it holds the
//! listener the program dials and answers the handshake, so the link is up when the open returns.
//! What the test waits for is the program's: its dial and its end. A peer's two lists are held equal
//! on both libraries. A client's are the cell `z_info_routers_zid 0 scene-client-of-a-peer` and the
//! cell `z_info_peers_zid 0 scene-client-of-a-peer`, each library held to its own.

use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use wz_host_test_support::stall::until;
use wz_integration_tests::common::{
    compile_pico_source, wz_capi_pico_cdylib, zenoh_pico_include_dirs, zenoh_pico_library_dir,
    zenoh_pico_shared_library,
};
use wz_integration_tests::two_libraries::{each_its_own, Answer, JudgedCell};
use wz_session_wire_fixtures::{craft_initack_wire_with_caps, craft_openack_wire};

/// A session of the mode and to the endpoint the command line gives.
const PROBE: &str = r#"#include <stdio.h>
#include "zenoh-pico.h"

static void count(const z_id_t *id, void *context) {
    (void)id;
    (*(int *)context)++;
}

static int listed(z_result_t (*list)(const z_loaned_session_t *, z_moved_closure_zid_t *),
                  const z_loaned_session_t *session) {
    int nodes = 0;
    z_owned_closure_zid_t closure;
    z_closure_zid(&closure, count, NULL, &nodes);
    if (list(session, z_move(closure)) < 0) return -1;
    return nodes;
}

int main(int argc, char **argv) {
    if (argc < 3) { fprintf(stderr, "usage: probe <mode> <endpoint>\n"); return 2; }

    z_owned_config_t config;
    z_config_default(&config);
    if (zp_config_insert(z_loan_mut(config), Z_CONFIG_MODE_KEY, argv[1]) < 0) return 1;
    if (zp_config_insert(z_loan_mut(config), Z_CONFIG_CONNECT_KEY, argv[2]) < 0) return 1;
    z_owned_session_t session;
    z_result_t rc = z_open(&session, z_move(config), NULL);
    if (rc < 0) { printf("open=%d\n", (int)rc); return 1; }

    printf("routers=%d\n", listed(z_info_routers_zid, z_loan(session)));
    printf("peers=%d\n", listed(z_info_peers_zid, z_loan(session)));
    z_drop(z_move(session));
    return 0;
}
"#;

/// The resolutions of a session's numbers and request ids (2 and 2, as an InitAck packs them) and
/// the batch size the peer states: no more than either library asks for, which both refuse.
const SN_RES: u8 = 2 | (2 << 2);
const BATCH: u16 = 1024;

/// Read one message of a stream link and answer it with `reply`, each behind its two bytes of length.
fn answer(link: &mut TcpStream, reply: &[u8]) {
    let mut len = [0; 2];
    link.read_exact(&mut len).expect("the length of a message");
    let mut message = vec![0; usize::from(u16::from_le_bytes(len))];
    link.read_exact(&mut message).expect("the message");
    let len = u16::try_from(reply.len()).expect("a handshake reply of two bytes of length");
    let framed = [&len.to_le_bytes()[..], reply].concat();
    link.write_all(&framed).expect("the reply is written");
}

/// The dial that has reached `listener`, blocking as the test reads and writes it, or none yet.
fn dialled(listener: &TcpListener) -> Option<TcpStream> {
    listener
        .set_nonblocking(true)
        .expect("a listener that is asked");
    match listener.accept() {
        Ok((link, _)) => {
            link.set_nonblocking(false).expect("a link that blocks");
            Some(link)
        }
        Err(why) if why.kind() == ErrorKind::WouldBlock => None,
        Err(why) => panic!("the listener takes no dial: {why}"),
    }
}

/// What the ended `program` printed.
fn printed(program: &mut Child) -> String {
    let mut stdout = String::new();
    program
        .stdout
        .take()
        .expect("its output is piped")
        .read_to_string(&mut stdout)
        .expect("its output is text");
    stdout
}

/// The program `probe` of the library in `libdir`, run to its end with `argument` and the address of
/// this test as the peer it dials: what it prints, and what its session said to the peer once open. A
/// program that ends without dialling fails here with what it said.
pub(super) fn run(probe: &Path, libdir: &Path, argument: &str) -> (String, Vec<u8>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a listener of the kernel's port");
    let address = listener.local_addr().expect("the port the kernel chose");
    let mut program = Command::new(probe)
        .args([argument, &format!("tcp/{address}")])
        .env("LD_LIBRARY_PATH", libdir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap_or_else(|why| panic!("{} did not run: {why}", probe.display()));
    let first = until("the program's dial, or its end", || {
        dialled(&listener).map(Ok).or_else(|| {
            let ended = program
                .try_wait()
                .expect("the program is this test's child");
            ended.map(Err)
        })
    });
    let mut link = first.unwrap_or_else(|status| {
        panic!(
            "{} ended ({status}) for {argument} and never dialled, and said:\n{}",
            probe.display(),
            printed(&mut program)
        )
    });
    answer(
        &mut link,
        &craft_initack_wire_with_caps(&[0xC0, 0x01], SN_RES, BATCH),
    );
    answer(&mut link, &craft_openack_wire(0));
    // The link is held to the program's end: one that closed first would leave the session no node.
    // The end is asked for before the link is read, so the last read has all the program said.
    link.set_nonblocking(true).expect("a link that is asked");
    let mut said = Vec::new();
    let status = until("the program's end", || {
        let ended = program
            .try_wait()
            .expect("the program is this test's child");
        // A program that is done may reset the link: what it said before is all there is.
        let _ = link.read_to_end(&mut said);
        ended
    });
    drop(link);
    let stdout = printed(&mut program);
    assert!(
        status.success(),
        "{} failed for {argument}, and said:\n{stdout}",
        probe.display()
    );
    (stdout, said)
}

/// What the program of the library in `libdir` lists of a session of `mode`.
fn lists(probe: &Path, libdir: &Path, mode: &str) -> String {
    run(probe, libdir, mode).0
}

/// The C program `source` compiled against the library `name` of `libdir`, in a directory of its own
/// in `dir`.
pub(super) fn compiled(dir: &Path, libdir: &Path, name: &str, source: &str) -> PathBuf {
    let dir = dir.join(name);
    std::fs::create_dir_all(&dir).expect("the build directory of one library");
    let src = dir.join("probe.c");
    std::fs::write(&src, source).expect("write the probe source");
    compile_pico_source(&src, &dir, &zenoh_pico_include_dirs(), libdir, name)
        .unwrap_or_else(|diag| panic!("the probe does not link against {name}\n{diag}"))
}

/// A client linked to a peer lists it under the peers on wz, as zenoh-pico's header promises, and
/// under the routers on zenoh-pico, whose body lists by the session's own role; a peer linked to a
/// peer lists it under the peers on both. Turned red by either library naming the node in another
/// list.
#[test]
#[ignore = "links the CMake-built libzenohpico.so oracle; run by run-ci Layer E, \
            whose ignored-test sweep carries no --skip token this file matches"]
fn a_client_lists_the_peer_it_dialled_as_each_library_does() {
    // Through the registered resolver, not a path join: Layer A4 reads a test's foreign class off
    // the resolver functions its call graph names.
    let reference = zenoh_pico_shared_library();
    assert!(
        reference.is_file(),
        "the reference libzenohpico.so vanished between resolution and use"
    );
    let dir = tempfile::tempdir().expect("tempdir for the compiled probes");
    let cdylib = wz_capi_pico_cdylib();
    let wz_libdir = cdylib.parent().expect("cdylib has a parent");
    let pico_libdir = zenoh_pico_library_dir();
    let on_wz = compiled(dir.path(), wz_libdir, "wz_capi_pico", PROBE);
    let on_pico = compiled(dir.path(), &pico_libdir, "zenohpico", PROBE);

    let answers = |routers: u8, peers: u8| format!("routers={routers}\npeers={peers}\n");
    each_its_own(
        &[
            JudgedCell::named("z_info_routers_zid 0 scene-client-of-a-peer"),
            JudgedCell::named("z_info_peers_zid 0 scene-client-of-a-peer"),
        ],
        Answer {
            said: lists(&on_pico, &pico_libdir, "client"),
            own: answers(1, 0),
        },
        Answer {
            said: lists(&on_wz, wz_libdir, "client"),
            own: answers(0, 1),
        },
    );
    assert_eq!(lists(&on_pico, &pico_libdir, "peer"), answers(0, 1));
    assert_eq!(lists(&on_wz, wz_libdir, "peer"), answers(0, 1));
}

/// A program that ends before it dials ends the wait for its dial and fails the run by name. Turned
/// red, as a run that says it waits and never ends, by a wait for the dial alone.
#[test]
#[should_panic(expected = "never dialled")]
fn a_program_that_ends_before_it_dials_fails_the_run() {
    lists(Path::new("false"), Path::new("."), "client");
}
