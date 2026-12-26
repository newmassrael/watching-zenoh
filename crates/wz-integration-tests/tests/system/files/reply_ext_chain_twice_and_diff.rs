// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a querier is handed of a Reply whose own extension chain carries an
//! extension that is not mandatory, read off what its reply callback prints on each original and
//! on wz in that original's place. The querier dials this test, asks once, and is answered with two
//! Replies, the first with no extension and the second with one, and then the final. It is a pico
//! program compiled once against the real zenoh-pico and once against `wz-capi-pico`, and a zenoh-c
//! program compiled once against the real zenoh-c and once against `wz-capi-c`. Both wz arms are
//! held to what zenoh-c printed.
//!
//! zenoh's reader of a Reply's chain reads past an entry that is not mandatory
//! (`commons/zenoh-codec/src/zenoh/reply.rs` @
//! `let (u, ext) = extension::read(reader, "Reply", ext)?;`). What zenoh-pico does with one is
//! judged by the cell `z_get 0 scene-reply-with-an-extension`, so its own answer is written here.
//!
//! ## Why no read here waits for ever
//!
//! The querier dials, so nothing depends on when its original next looks for a connection: a
//! zenoh-pico that listens looks once a second (`vendor/zenoh-pico/src/transport/unicast/accept.c` @
//! `return _z_fut_fn_result_wake_up_after(1000);`). Its program ends where its open or its get is
//! refused, and the link ends with the program, so a read of the link has a message or that end.
//! Once answered, a library either tells the get done, at the final or at the latest by the get's
//! own timeout, or lets go of the link of a peer it cannot read, as zenoh-pico does: this test
//! waits for whichever comes. No time is a verdict.
//!
//! ## The oracles are build products
//!
//! `libzenohpico.so` and the zenoh-c library are the `zenoh-pico` and `zenoh-c` test fixtures,
//! so the row belongs to Layer C1cc.

use std::collections::BTreeSet;
use std::io::{ErrorKind, Read};
use std::net::{TcpListener, TcpStream};
use std::path::Path;

use wz_codecs::wire_const::{
    FLAG_T_FRAME_R, FLAG_T_Z, N_MID_RESPONSE, N_MID_RESPONSE_FINAL, T_MID_FRAME,
};
use wz_host_test_support::stall::until;
use wz_integration_tests::two_libraries::{each_its_own, Answer, JudgedCell};
use wz_session_core::inbound::{parse_inbound, InboundFrame};
use wz_session_core::network_message::{parse_frame_payload, NetworkMessage};

use super::four_libraries::{on_each, Running};
use super::one_dialled_peer::{send, session_of};

/// The length of the payload of the Reply that carries no extension, by which the querier's
/// prints name it: the control, which every querier is handed.
const CONTROL_LEN: usize = 11;
/// The length of the payload of the Reply whose chain carries an extension.
const PROBE_LEN: usize = 22;

/// The pico querier: a client of `argv[1]` that asks once and prints the length of the payload of
/// each reply it is handed.
const PICO_QUERIER: &str = r#"
#include <stdio.h>
#include <unistd.h>
#include <zenoh-pico.h>

static void on_reply(z_loaned_reply_t *reply, void *context) {
    (void)context;
    if (z_reply_is_ok(reply)) {
        const z_loaned_sample_t *sample = z_reply_ok(reply);
        printf("reply %u\n", (unsigned)z_bytes_len(z_sample_payload(sample)));
    }
}

static void on_done(void *context) {
    (void)context;
    printf("get done\n");
}

int main(int argc, char **argv) {
    setvbuf(stdout, NULL, _IONBF, 0);
    if (argc < 2) return 2;
    z_owned_config_t config;
    z_config_default(&config);
    zp_config_insert(z_loan_mut(config), Z_CONFIG_MODE_KEY, "client");
    zp_config_insert(z_loan_mut(config), Z_CONFIG_CONNECT_KEY, argv[1]);
    z_owned_session_t s;
    if (z_open(&s, z_move(config), NULL) < 0) return 1;
    z_view_keyexpr_t ke;
    z_view_keyexpr_from_str(&ke, "demo/reply/**");
    z_get_options_t options;
    z_get_options_default(&options);
    options.consolidation = z_query_consolidation_none();
    options.timeout_ms = 600000;
    z_owned_closure_reply_t callback;
    z_closure(&callback, on_reply, on_done, NULL);
    if (z_get(z_loan(s), z_loan(ke), "", z_move(callback), &options) < 0) return 1;
    getchar();
    _exit(0);
}
"#;

/// The zenoh-c querier: the pico one's twin in zenoh-c's interface.
const ZENOH_C_QUERIER: &str = r#"
#define _GNU_SOURCE
#include <stdio.h>
#include <unistd.h>
#include "zenoh.h"

static void on_reply(z_loaned_reply_t *reply, void *context) {
    (void)context;
    if (z_reply_is_ok(reply)) {
        const z_loaned_sample_t *sample = z_reply_ok(reply);
        printf("reply %u\n", (unsigned)z_bytes_len(z_sample_payload(sample)));
    }
}

static void on_done(void *context) {
    (void)context;
    printf("get done\n");
}

int main(int argc, char **argv) {
    setvbuf(stdout, NULL, _IONBF, 0);
    if (argc < 2) return 2;
    z_owned_config_t config;
    z_config_default(&config);
    char endpoints[160];
    snprintf(endpoints, sizeof endpoints, "[\"%s\"]", argv[1]);
    zc_config_insert_json5(z_loan_mut(config), "mode", "\"client\"");
    zc_config_insert_json5(z_loan_mut(config), "scouting/multicast/enabled", "false");
    zc_config_insert_json5(z_loan_mut(config), "connect/endpoints", endpoints);
    z_owned_session_t s;
    if (z_open(&s, z_move(config), NULL) < 0) return 1;
    z_view_keyexpr_t ke;
    z_view_keyexpr_from_str(&ke, "demo/reply/**");
    z_get_options_t options;
    z_get_options_default(&options);
    options.consolidation = z_query_consolidation_none();
    options.timeout_ms = 600000;
    z_owned_closure_reply_t callback;
    z_closure(&callback, on_reply, on_done, NULL);
    if (z_get(z_loan(s), z_loan(ke), "", z_move(callback), &options) < 0) return 1;
    getchar();
    _exit(0);
}
"#;

/// `value` as a zenoh variable-length integer.
fn zint(mut value: u64) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            out.push(byte);
            return out;
        }
        out.push(byte | 0x80);
    }
}

/// The next message on `link`, or `None` at its end.
fn receive(link: &mut TcpStream) -> Option<Vec<u8>> {
    let mut len = [0u8; 2];
    link.read_exact(&mut len).ok()?;
    let mut message = vec![0u8; usize::from(u16::from_le_bytes(len))];
    link.read_exact(&mut message).ok()?;
    Some(message)
}

/// A reliable Frame numbered `sn` carrying `message`.
fn frame(sn: u64, message: &[u8]) -> Vec<u8> {
    let mut wire = vec![T_MID_FRAME | FLAG_T_FRAME_R];
    wire.extend_from_slice(&zint(sn));
    wire.extend_from_slice(message);
    wire
}

/// A key expression on the wire with no scope: a zero id and the suffix `key`.
fn named(key: &str) -> Vec<u8> {
    let mut wire = zint(0);
    wire.extend_from_slice(&zint(key.len() as u64));
    wire.extend_from_slice(key.as_bytes());
    wire
}

/// A Response to `rid` on `key` whose Reply carries a Put of `len` bytes, its own chain the
/// unit extension 0x0E, which is not mandatory, when `with_ext`.
fn response(rid: u64, key: &str, len: usize, with_ext: bool) -> Vec<u8> {
    // The envelope's N flag: the key expression has a suffix.
    let mut wire = vec![N_MID_RESPONSE | 0x20];
    wire.extend_from_slice(&zint(rid));
    wire.extend_from_slice(&named(key));
    // The Reply (0x04), its Z flag set when a chain follows, and the chain's one entry, the last.
    if with_ext {
        wire.extend_from_slice(&[0x04 | FLAG_T_Z, 0x0E]);
    } else {
        wire.push(0x04);
    }
    // A Put (0x01) with no timestamp, encoding or chain.
    wire.push(0x01);
    wire.extend_from_slice(&zint(len as u64));
    wire.resize(wire.len() + len, 0x5a);
    wire
}

/// The ResponseFinal of `rid`.
fn response_final(rid: u64) -> Vec<u8> {
    let mut wire = vec![N_MID_RESPONSE_FINAL];
    wire.extend_from_slice(&zint(rid));
    wire
}

/// The id of the first Request `link` carries, read past every other message; none where the link
/// ended without one.
fn request_id(link: &mut TcpStream) -> Option<u64> {
    loop {
        let message = receive(link)?;
        let Ok(InboundFrame::Frame { payload, .. }) = parse_inbound(&message) else {
            continue;
        };
        let records = parse_frame_payload(&payload).unwrap_or_default();
        let asked = records.into_iter().find_map(|record| match record {
            NetworkMessage::Request(request) => Some(u64::from(request.rid)),
            _ => None,
        });
        if asked.is_some() {
            return asked;
        }
    }
}

/// Whether the other end of `link`, which is asked and does not block, let go of it; what it still
/// says is read past.
fn let_go(link: &mut TcpStream) -> bool {
    let mut chunk = [0u8; 1024];
    loop {
        match link.read(&mut chunk) {
            Ok(0) => return true,
            Ok(_) => {}
            Err(why) => return why.kind() != ErrorKind::WouldBlock,
        }
    }
}

/// The lengths of the payloads the callback of `querier` was handed, answered by this test, and
/// all its program printed.
fn handed(querier: &Path) -> (BTreeSet<usize>, String) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a listener of the kernel's port");
    let address = listener.local_addr().expect("the port the kernel chose");
    let mut querier = Running::of(querier, &[format!("tcp/{address}")]);
    let mut link = session_of(querier.child(), &listener)
        .unwrap_or_else(|status| querier.fail(&format!("ended ({status}) and never dialled")));
    let rid = request_id(&mut link)
        .unwrap_or_else(|| querier.fail("the querier let go of its link and never asked"));
    // Each in a batch of its own, so a refusal of the second leaves the first handed over.
    let answers = [
        response(rid, "demo/reply/control", CONTROL_LEN, false),
        response(rid, "demo/reply/probe", PROBE_LEN, true),
        response_final(rid),
    ];
    for (sn, answer) in (0..).zip(&answers) {
        send(&mut link, &frame(sn, answer));
    }
    link.set_nonblocking(true).expect("a link that is asked");
    until("the get's end, or the link's", || {
        let_go(&mut link) || querier.printed().contains("get done")
    });
    querier.let_go();
    let printed = querier.its_end();
    let got = printed
        .lines()
        .filter_map(|line| line.strip_prefix("reply "))
        .map(|len| len.parse().expect("the length of a payload"))
        .collect();
    (got, printed)
}

/// The bytes this file writes for the two Replies are the Responses wz's own codec reads: a
/// Reply with no chain and one whose chain is the one unit entry. Turned red by a `response`
/// that writes another message than the one the graded row describes.
// wz-proves: none -- reads the bytes this file writes with wz's own codec; no original runs
#[test]
fn the_replies_this_row_sends_read_as_responses() {
    for with_ext in [false, true] {
        let records = parse_frame_payload(&response(7, "demo/reply/probe", PROBE_LEN, with_ext))
            .expect("a Response wz's codec reads");
        assert!(
            matches!(records.as_slice(), [NetworkMessage::Response(_)]),
            "{records:?}"
        );
    }
}

/// Each wz arm is handed both Replies, as zenoh-c is: one with no extension and one whose own
/// chain carries an extension that is not mandatory. zenoh-pico alone refuses the second. Turned
/// red by a session of either interface that refuses the extension, or by a zenoh-pico that hands
/// it over.
// wz-proves: none -- grades a Reply's own extension on both wz interfaces against both originals
#[test]
#[ignore = "cc-compiles a querier against both pico and both zenoh-c libraries and answers each \
            of them; run by run-ci Layer C1cc"]
fn a_reply_carrying_an_extension_is_refused_by_zenoh_pico_alone_on_wz_and_on_the_original() {
    let dir = tempfile::tempdir().expect("tempdir");
    let on = on_each(dir.path(), PICO_QUERIER, ZENOH_C_QUERIER);

    let (pico, pico_said) = handed(&on.zenoh_pico);
    let (zenoh_c, zenoh_c_said) = handed(&on.zenoh_c);
    assert_eq!(
        zenoh_c,
        BTreeSet::from([CONTROL_LEN, PROBE_LEN]),
        "zenoh-c hands its querier both Replies:\n{zenoh_c_said}"
    );
    let (wz_pico, wz_pico_said) = handed(&on.wz_pico);
    eprintln!("--- zenoh-pico ---\n{pico_said}\n--- wz pico ---\n{wz_pico_said}");
    each_its_own(
        &[JudgedCell::named("z_get 0 scene-reply-with-an-extension")],
        Answer {
            said: pico,
            own: BTreeSet::from([CONTROL_LEN]),
        },
        Answer {
            said: wz_pico,
            own: zenoh_c.clone(),
        },
    );
    let (wz_zenoh_c, said) = handed(&on.wz_zenoh_c);
    assert_eq!(
        wz_zenoh_c, zenoh_c,
        "wz's zenoh-c library, against zenoh-c:\n{said}"
    );
}
