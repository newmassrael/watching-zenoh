// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a client's `z_open` answers, and what the peer it dialled hears, when that peer answers its
//! handshake with what it refuses, and when the first of the peers it names answers nothing, on
//! wz's pico ABI and on the real `libzenohpico.so`.

use std::io::Read;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use wz_codecs::wire_const::T_MID_CLOSE;
use wz_host_test_support::stall::until;
use wz_integration_tests::common::{
    wz_capi_pico_cdylib, zenoh_pico_library_dir, zenoh_pico_shared_library,
};
use wz_integration_tests::two_libraries::{each_its_own, Answer, JudgedCell};
use wz_session_wire_fixtures::{
    craft_initack_wire_with_caps, craft_initack_wire_with_patch, craft_openack_wire_with_lease,
    FLAG_T_INIT_S, T_MID_KEEP_ALIVE, T_MID_OPEN,
};

use super::one_dialled_peer::{answer, dial_of, printed, read_message, send, session_of};
use super::pico_node_lists_twice_and_diff::compiled;

/// Opens a client on the connect locators the command line gives behind its connect timeout, in
/// milliseconds, or `none`, says the code and, of one with a timeout, whether the open was over
/// before a silent handshake would be, and lets go of the session.
const PROGRAM: &str = r#"#include <stdio.h>
#include <string.h>
#include "zenoh-pico.h"

// Under the 10 s both libraries give a handshake that is not answered.
#define HANDSHAKE_MS 8000

int main(int argc, char **argv) {
    if (argc < 3) { fprintf(stderr, "usage: program <timeout|none> <endpoint>...\n"); return 2; }
    z_owned_config_t config;
    z_config_default(&config);
    if (zp_config_insert(z_loan_mut(config), Z_CONFIG_MODE_KEY, "client") < 0) return 1;
    if (strcmp(argv[1], "none") != 0 &&
        zp_config_insert(z_loan_mut(config), Z_CONFIG_CONNECT_TIMEOUT_KEY, argv[1]) < 0) return 1;
    for (int i = 2; i < argc; i++) {
        if (zp_config_insert(z_loan_mut(config), Z_CONFIG_CONNECT_KEY, argv[i]) < 0) return 1;
    }
    z_owned_session_t session;
    z_clock_t began = z_clock_now();
    z_result_t rc = z_open(&session, z_move(config), NULL);
    printf("open=%d\n", (int)rc);
    if (strcmp(argv[1], "none") != 0)
        printf("within_a_handshake=%d\n", z_clock_elapsed_ms(&began) < HANDSHAKE_MS);
    if (rc == Z_OK) z_drop(z_move(session));
    return 0;
}
"#;

/// The program on the real library and on wz, in `dir`.
fn programs(dir: &Path) -> (PathBuf, PathBuf) {
    // Through the registered resolver, not a path join: Layer A4 reads a test's foreign class off
    // the resolver functions its call graph names.
    let reference = zenoh_pico_shared_library();
    assert!(
        reference.is_file(),
        "the reference libzenohpico.so vanished between resolution and use"
    );
    let cdylib = wz_capi_pico_cdylib();
    let wz_libdir = cdylib.parent().expect("cdylib has a parent");
    (
        compiled(dir, &zenoh_pico_library_dir(), "zenohpico", PROGRAM),
        compiled(dir, wz_libdir, "wz_capi_pico", PROGRAM),
    )
}

/// A listener of a port the kernel chose, and the locator that dials it.
fn listener() -> (TcpListener, String) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a listener of the kernel's port");
    let address = listener.local_addr().expect("the port the kernel chose");
    (listener, format!("tcp/{address}"))
}

/// `program` run with `args`.
fn run(program: &Path, args: &[&str]) -> Child {
    Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap_or_else(|why| panic!("{} did not run: {why}", program.display()))
}

/// What `program` said by its end.
fn said(mut program: Child) -> String {
    let status = until("the program's end", || {
        program
            .try_wait()
            .expect("the program is this test's child")
    });
    let said = printed(&mut program);
    assert!(status.success(), "the program failed ({status}): {said}");
    said
}

/// What `program` says when the peer it dials answers its InitSyn with `reply`, and what it then
/// writes to that peer, up to the link's end.
fn answered(program: &Path, reply: &[u8]) -> (String, Vec<u8>) {
    let (listener, locator) = listener();
    let mut program = run(program, &["none", &locator]);
    let mut link = dial_of(&mut program, &listener).expect("the program dials its one locator");
    answer(&mut link, reply);
    let mut after = Vec::new();
    link.read_to_end(&mut after).expect("the link's end");
    (said(program), after)
}

/// A client whose InitSyn is answered with an InitAck of a wider resolution than it offered, with
/// one of a newer patch, with one past both, or with a message that is no InitAck, answers the same code on both
/// libraries, whose open tells the three apart (`vendor/zenoh-pico/src/transport/unicast/transport.c` @
/// `ret = _Z_ERR_TRANSPORT_OPEN_SN_RESOLUTION;`, and of the patch, read last, `ret = _Z_ERR_GENERIC;`). What the
/// peer then reads is each library's own: nothing from zenoh-pico, a Close from wz, GENERIC for the
/// patch, an extension of the InitAck, and INVALID for the rest: cell `z_open 0 scene-refused-answer`.
/// Turned red by a refused answer read as any failed open, or a session that ends its handshake
/// with nothing told.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "links the CMake-built libzenohpico.so oracle; run by run-ci Layer E, \
            whose ignored-test sweep carries no --skip token this file matches"]
fn a_refused_answer_names_its_cause_and_tells_the_peer() {
    let dir = tempfile::tempdir().expect("tempdir for the compiled programs");
    let (on_pico, on_wz) = programs(dir.path());
    // Both libraries offer 2 for the sequence numbers (the low two bits) and for the request ids
    // (the two above).
    let init_ack = |resolution| craft_initack_wire_with_caps(&[0xC0, 0x01], resolution, 1024);
    // Both offer the patch 1.
    let newer_patch = craft_initack_wire_with_patch(&[0xC0, 0x01], 2);
    let mut both = newer_patch.clone();
    // The byte of the resolutions, behind the header, the version, the role and an id of four.
    both[7] = 0x0b;
    for (case, reply, code, reason) in [
        ("sequence numbers", init_ack(0x0b), "open=-101\n", 0x02),
        ("request ids", init_ack(0x0e), "open=-101\n", 0x02),
        ("a newer patch", newer_patch, "open=-128\n", 0x00),
        ("a newer patch and the numbers", both, "open=-128\n", 0x00),
        ("a KeepAlive", vec![T_MID_KEEP_ALIVE], "open=-117\n", 0x02),
    ] {
        let said = |program| (case, answered(program, &reply));
        let own = |after: &[u8]| (case, (code.to_owned(), after.to_vec()));
        each_its_own(
            &[JudgedCell::named("z_open 0 scene-refused-answer")],
            Answer {
                said: said(&on_pico),
                own: own(&[]),
            },
            Answer {
                said: said(&on_wz),
                own: own(&[2, 0, 0x03, reason]),
            },
        );
    }
}

/// What `program` says when the peer it dials answers under the id `named` reads out of the
/// program's InitSyn, and the message it wrote to that peer next, whose handshake goes on where that
/// message is an OpenSyn.
fn answered_under(program: &Path, named: impl FnOnce(&[u8]) -> Vec<u8>) -> (String, Vec<u8>) {
    let (listener, locator) = listener();
    let mut program = run(program, &["none", &locator]);
    let mut link = dial_of(&mut program, &listener).expect("the program dials its one locator");
    let init_syn = read_message(&mut link);
    // The byte of the role and of the id's length less one, then the id, of four as crafted.
    let id = named(&init_syn);
    let mut reply = craft_initack_wire_with_caps(&[0xC0, 0x01], 0x0a, 1024);
    let length = u8::try_from(id.len() - 1).expect("an id of sixteen bytes at most");
    reply[2] = length << 4 | reply[2] & 0x0f;
    reply.splice(3..7, id);
    send(&mut link, &reply);
    let next = read_message(&mut link);
    let message = next[0] & 0x1f;
    // A Close says its reason; an OpenSyn's fields are each library's own.
    let told = if message == T_MID_CLOSE {
        vec![message, next[1]]
    } else {
        send(&mut link, &craft_openack_wire_with_lease(0, 600_000));
        vec![message]
    };
    link.read_to_end(&mut Vec::new()).expect("the link's end");
    (said(program), told)
}

/// A client answered under its own id opens a session with itself on zenoh-pico, which compares
/// the two nowhere, and none on wz, whose Close tells the peer the link is to itself, as zenoh's
/// does: cell `z_open 0 scene-own-id`. Turned red by an answer whose id is not compared, or one
/// refused as a message that does not read.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "links the CMake-built libzenohpico.so oracle; run by run-ci Layer E, \
            whose ignored-test sweep carries no --skip token this file matches"]
fn an_answer_of_the_clients_own_id_opens_no_session() {
    let dir = tempfile::tempdir().expect("tempdir for the compiled programs");
    let (on_pico, on_wz) = programs(dir.path());
    let answered_by_itself = |program: &Path| {
        answered_under(program, |init_syn| {
            init_syn[3..4 + usize::from(init_syn[2] >> 4)].to_vec()
        })
    };
    each_its_own(
        &[JudgedCell::named("z_open 0 scene-own-id")],
        Answer {
            said: answered_by_itself(&on_pico),
            own: ("open=0\n".to_owned(), vec![T_MID_OPEN]),
        },
        Answer {
            said: answered_by_itself(&on_wz),
            own: ("open=-102\n".to_owned(), vec![T_MID_CLOSE, 0x07]),
        },
    );
}

/// What `program` says when the peer it dials answers with an InitAck that states no sizes, and
/// whether it went on to its OpenSyn, whose handshake that peer then ends.
fn answered_without_sizes(program: &Path) -> (String, bool) {
    let (listener, locator) = listener();
    let mut program = run(program, &["none", &locator]);
    let mut link = dial_of(&mut program, &listener).expect("the program dials its one locator");
    let init_syn = read_message(&mut link);
    assert_ne!(
        init_syn[0] & FLAG_T_INIT_S,
        0,
        "the program offers a batch of its own: {init_syn:02x?}"
    );
    let mut reply = craft_initack_wire_with_caps(&[0xC0, 0x01], 0x0a, 1024);
    // The sizes stand behind the header, the version, the role and an id of four.
    reply[0] &= !FLAG_T_INIT_S;
    reply.drain(7..10);
    send(&mut link, &reply);
    let goes_on = link.peek(&mut [0]).expect("an answer, or the link's end") != 0;
    if goes_on {
        let next = read_message(&mut link);
        assert_eq!(next[0] & 0x1f, T_MID_OPEN, "{next:02x?}");
        send(&mut link, &craft_openack_wire_with_lease(0, 600_000));
        link.read_to_end(&mut Vec::new()).expect("the link's end");
    }
    (said(program), goes_on)
}

/// A peer that took back its batch to the one it was offered and states none in its InitAck, as a
/// zenoh-pico built with a batch of 65535 does, is read as stating 65535. zenoh-pico refuses it for
/// a batch wider than its own, and wz opens over the smaller of the two, as zenoh does: cell
/// `z_open 0 scene-unstated-batch`. Turned red by an InitAck refused for the batch it names.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "links the CMake-built libzenohpico.so oracle; run by run-ci Layer E, \
            whose ignored-test sweep carries no --skip token this file matches"]
fn an_answer_that_states_no_batch_opens_on_wz_alone() {
    let dir = tempfile::tempdir().expect("tempdir for the compiled programs");
    let (on_pico, on_wz) = programs(dir.path());
    each_its_own(
        &[JudgedCell::named("z_open 0 scene-unstated-batch")],
        Answer {
            said: answered_without_sizes(&on_pico),
            own: ("open=-101\n".to_owned(), false),
        },
        Answer {
            said: answered_without_sizes(&on_wz),
            own: ("open=0\n".to_owned(), true),
        },
    );
}

/// A client answered under an id of zero bytes, which names no node, opens a session with it on
/// zenoh-pico, which reads the id nowhere, and none on wz, whose Close tells the peer its message
/// was not one, as zenoh's decoder refuses it whole: cell `z_open 0 scene-peer-of-a-zero-id`. The
/// CONTROL is the same answer with one byte of the id that is not zero. Turned red by an id of zero
/// read as a node's.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "links the CMake-built libzenohpico.so oracle; run by run-ci Layer E, \
            whose ignored-test sweep carries no --skip token this file matches"]
fn an_answer_of_a_zero_id_opens_no_session() {
    let dir = tempfile::tempdir().expect("tempdir for the compiled programs");
    let (on_pico, on_wz) = programs(dir.path());
    let opened = || ("open=0\n".to_owned(), vec![T_MID_OPEN]);
    let node = answered_under(&on_wz, |_| vec![0, 0, 0, 1]);
    assert_eq!(node, opened(), "CONTROL");
    let of_zero = |program: &Path| answered_under(program, |_| vec![0; 4]);
    each_its_own(
        &[JudgedCell::named("z_open 0 scene-peer-of-a-zero-id")],
        Answer {
            said: of_zero(&on_pico),
            own: opened(),
        },
        Answer {
            said: of_zero(&on_wz),
            own: ("open=-102\n".to_owned(), vec![T_MID_CLOSE, 0x02]),
        },
    );
}

/// What `program` says when the first locator it dials is silent and the second answers as a peer
/// does, and whether it opened its session over the second.
fn behind_a_silent_peer(program: &Path, timeout: &str) -> (String, bool) {
    let (silent, first) = listener();
    let (answers, second) = listener();
    // Both libraries walk the connect locators last inserted first.
    let mut program = run(program, &[timeout, &second, &first]);
    let link = session_of(&mut program, &answers);
    let opened = link.is_ok();
    if let Ok(mut link) = link {
        link.read_to_end(&mut Vec::new())
            .expect("the session's end, of a program that lets go of it");
    }
    let said = said(program);
    drop(silent);
    (said, opened)
}

/// A client whose first connect locator is silent and whose second answers, its connect timeout
/// shorter than a handshake's own time, opens over the second on both libraries. zenoh-pico waits
/// the silent one's handshake out before it, past the timeout; wz gives the silent one the timeout
/// and dials the second then: cell `z_open 0 scene-silent-endpoint-first`. The CONTROL is wz with no
/// timeout stated, which tries each locator once and opens over the second. Turned red by an open
/// whose timeout ends it before its second locator was dialled, or one whose silent locator holds
/// it past the timeout.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "links the CMake-built libzenohpico.so oracle; run by run-ci Layer E, \
            whose ignored-test sweep carries no --skip token this file matches"]
fn a_silent_endpoint_holds_an_open_to_its_timeout() {
    let dir = tempfile::tempdir().expect("tempdir for the compiled programs");
    let (on_pico, on_wz) = programs(dir.path());
    let control = behind_a_silent_peer(&on_wz, "none");
    assert_eq!(control, ("open=0\n".to_owned(), true), "CONTROL");
    let opened = |within: u8| (format!("open=0\nwithin_a_handshake={within}\n"), true);
    each_its_own(
        &[JudgedCell::named("z_open 0 scene-silent-endpoint-first")],
        Answer {
            said: behind_a_silent_peer(&on_pico, "1000"),
            own: opened(0),
        },
        Answer {
            said: behind_a_silent_peer(&on_wz, "1000"),
            own: opened(1),
        },
    );
}
