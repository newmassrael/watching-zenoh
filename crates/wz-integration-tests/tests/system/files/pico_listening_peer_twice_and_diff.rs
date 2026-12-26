// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A peer that listens and nobody has a session with, on wz's pico ABI and on the real
//! `libzenohpico.so`: what its put answers, the cell `z_put 0 scene-peer-no-link`, and what it
//! writes to a node that asks for a session and offers no extension, the cell
//! `z_open 0 scene-init-ack-no-extension`.

use std::io::Read as _;
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::process::{Command, Stdio};

use wz_codecs::wire_const::{FLAG_T_INIT_A, FLAG_T_INIT_S, FLAG_T_Z, PROTOCOL_VERSION, T_MID_INIT};
use wz_codegen_build::{enter_network, libtest_name, NetworkRun, BASE_NETWORK};
use wz_integration_tests::common::{
    read_captured, wz_capi_pico_cdylib, zenoh_pico_library_dir, zenoh_pico_shared_library,
    ChildGuard, PicoLibraryForm,
};
use wz_integration_tests::two_libraries::{each_its_own, lines_agree, Answer, JudgedCell};

use super::one_dialled_peer::send;
use super::pico_close_unread_twice_and_diff::says;
use super::pico_node_lists_twice_and_diff::compiled;

/// A peer that listens at the endpoint the command line gives, says what a put answers while nobody
/// has dialled it, and stands until its input ends.
const PROGRAM: &str = r#"#include <stdio.h>
#include "zenoh-pico.h"

int main(int argc, char **argv) {
    setvbuf(stdout, NULL, _IONBF, 0);
    if (argc < 2) { fprintf(stderr, "usage: probe <endpoint>\n"); return 2; }

    z_owned_config_t config;
    z_config_default(&config);
    if (zp_config_insert(z_loan_mut(config), Z_CONFIG_MODE_KEY, "peer") < 0) return 1;
    if (zp_config_insert(z_loan_mut(config), Z_CONFIG_LISTEN_KEY, argv[1]) < 0) return 1;
    z_owned_session_t session;
    z_result_t rc = z_open(&session, z_move(config), NULL);
    if (rc < 0) { printf("listen=%d\n", (int)rc); return 1; }
    z_view_keyexpr_t key;
    z_view_keyexpr_from_str(&key, "demo/alone");
    z_owned_bytes_t payload;
    z_bytes_copy_from_str(&payload, "unheard");
    printf("put=%d\n", (int)z_put(z_loan(session), z_loan(key), z_move(payload), NULL));
    printf("up\n");
    getchar();
    z_drop(z_move(session));
    return 0;
}
"#;

/// An InitSyn of a peer (the role's wire value 1) with a zid of four bytes, stating no sizes and
/// offering no extension.
const INIT_SYN: [u8; 7] = [T_MID_INIT, PROTOCOL_VERSION, 0x31, 0xC1, 0xC2, 0xC3, 0xC4];

/// Whether an InitAck says that extensions follow its body, and whether any byte does.
#[derive(Debug, PartialEq, Eq)]
struct Extensions {
    said: bool,
    there: bool,
}

/// What `init_ack` says of its extensions: they come behind its header, its version, the byte of its
/// zid's length and role and the zid, then the resolutions and the batch size where the header says
/// so, then its cookie behind one byte of length.
fn extensions_of(init_ack: &[u8]) -> Extensions {
    let zid = usize::from(init_ack[2] >> 4) + 1;
    let sizes = match init_ack[0] & FLAG_T_INIT_S {
        0 => 0,
        _ => 3,
    };
    let at = 3 + zid + sizes;
    let cookie = usize::from(init_ack[at]);
    assert!(
        cookie < 0x80,
        "a cookie of one byte of length: {init_ack:02x?}"
    );
    Extensions {
        said: init_ack[0] & FLAG_T_Z != 0,
        there: init_ack.len() > at + 1 + cookie,
    }
}

/// The program of the library `name` in `libdir`, listening at `address`: what its put answered, and
/// the InitAck it answered this test's InitSyn with.
fn listening(dir: &Path, libdir: &Path, name: &str, address: SocketAddr) -> (String, Extensions) {
    let program = compiled(dir, libdir, name, PROGRAM);
    let mut capture = tempfile::tempfile().expect("the program's capture");
    let child = Command::new(&program)
        .arg(format!("tcp/{address}"))
        .env("LD_LIBRARY_PATH", libdir)
        .stdin(Stdio::piped())
        .stdout(capture.try_clone().expect("a second handle of the capture"))
        .spawn()
        .unwrap_or_else(|why| panic!("{} did not run: {why}", program.display()));
    let mut program = ChildGuard::wrap("the peer that listens", child);
    says(&mut program, &mut capture, "up\n");

    let mut link = TcpStream::connect(address).expect("the program listens");
    send(&mut link, &INIT_SYN);
    let mut len = [0; 2];
    link.read_exact(&mut len).expect("the length of an InitAck");
    let mut init_ack = vec![0; usize::from(u16::from_le_bytes(len))];
    link.read_exact(&mut init_ack).expect("the InitAck");
    assert_eq!(
        init_ack[0] & (0x1f | FLAG_T_INIT_A),
        T_MID_INIT | FLAG_T_INIT_A,
        "the InitSyn is answered with an InitAck: {init_ack:02x?}"
    );
    (read_captured(&mut capture), extensions_of(&init_ack))
}

/// Where the program of each library listens, in the network of the test's own.
const PICO_AT: ([u8; 4], u16) = ([127, 0, 0, 1], 7447);
const WZ_AT: ([u8; 4], u16) = ([127, 0, 0, 1], 7448);

/// A put of a peer nobody has a session with is sent to nobody and answers `Z_OK` on both libraries:
/// zenoh-pico's header promises only that 0 is a success and says nothing of a link that is not there.
/// To an InitSyn with no extension zenoh-pico answers an InitAck whose header says extensions follow
/// and which ends at its cookie, so a node that reads the header reads past it; wz's says none and has
/// none. Turned red by a put of either library that answers otherwise, and by an InitAck of wz's whose
/// header and body disagree.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "links the CMake-built libzenohpico.so oracle; run by run-ci Layer E, \
            whose ignored-test sweep carries no --skip token this file matches"]
fn a_peer_nobody_dialled_puts_and_answers_an_init_on_each_library() {
    if enter_network(
        BASE_NETWORK,
        &libtest_name!(a_peer_nobody_dialled_puts_and_answers_an_init_on_each_library),
        &[
            wz_codegen_build::ZENOH_PICO_FIXTURE,
            PicoLibraryForm::stated().fixture(),
        ],
    ) == NetworkRun::RanInChild
    {
        return;
    }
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
    let (pico_put, pico_ack) = listening(
        dir.path(),
        &zenoh_pico_library_dir(),
        "zenohpico",
        PICO_AT.into(),
    );
    let (wz_put, wz_ack) = listening(dir.path(), wz_libdir, "wz_capi_pico", WZ_AT.into());

    let lines = |said: &str| said.lines().map(str::to_owned).collect::<Vec<_>>();
    let (pico_put, wz_put) = (lines(&pico_put), lines(&wz_put));
    assert_eq!(pico_put[0], "put=0", "the put is answered as sent");
    lines_agree(
        &wz_put.iter().map(String::as_str).collect::<Vec<_>>(),
        &pico_put.iter().map(String::as_str).collect::<Vec<_>>(),
    );
    each_its_own(
        &[JudgedCell::named("z_open 0 scene-init-ack-no-extension")],
        Answer {
            said: pico_ack,
            own: Extensions {
                said: true,
                there: false,
            },
        },
        Answer {
            said: wz_ack,
            own: Extensions {
                said: false,
                there: false,
            },
        },
    );
}
