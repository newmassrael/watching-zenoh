// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! `reply-ext-chain` -- what a querier is handed of a Reply whose own extension chain carries an
//! extension that is not mandatory, read off what its reply callback prints on each original and
//! on wz in that original's place. A peer listens and asks once; a bare initiator written here
//! opens a session with it, declares a queryable, and answers the query with two Replies, the
//! first with no extension and the second with one, then the final. The querier is a pico program
//! compiled once against the real zenoh-pico and once against `wz-capi-pico`, and a zenoh-c
//! program compiled once against the real zenoh-c and once against `wz-capi-c`. Both wz arms are
//! held to what zenoh-c printed.
//!
//! zenoh's reader of a Reply's chain reads past an entry that is not mandatory
//! (`commons/zenoh-codec/src/zenoh/reply.rs` @
//! `let (u, ext) = extension::read(reader, "Reply", ext)?;`). What zenoh-pico does with one is
//! judged by the cell `z_get 0 scene-reply-with-an-extension`, so its own answer is written here.
//!
//! ## The oracles are build products
//!
//! `libzenohpico.so` and the zenoh-c library are the `zenoh-pico` and `zenoh-c` test fixtures,
//! so the row belongs to Layer C1cc.

use std::collections::BTreeSet;
use std::fs::File;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use wz_codecs::wire_const::{
    D_MID_QUERYABLE, FLAG_T_FRAME_R, FLAG_T_INIT_A, FLAG_T_OPEN_A, FLAG_T_Z, N_MID_DECLARE,
    N_MID_RESPONSE, N_MID_RESPONSE_FINAL, PROTOCOL_VERSION, T_MID_FRAME, T_MID_INIT, T_MID_OPEN,
};
use wz_integration_tests::bounded::BoundedOutput as _;
use wz_integration_tests::common::{
    baked_library_dir, compile_zenoh_c_example, read_captured, wz_capi_c_cdylib,
    wz_capi_pico_cdylib, zenoh_c_oracle, zenoh_c_shared_library, zenoh_pico_include_dirs,
    zenoh_pico_library_dir, ChildGuard,
};
use wz_integration_tests::two_libraries::{each_its_own, Answer, JudgedCell};
use wz_session_core::inbound::{parse_inbound, InboundFrame};
use wz_session_core::network_message::{parse_frame_payload, NetworkMessage};
use wz_session_wire_fixtures::EXT_HDR_INIT_PATCH_ZINT;

/// The length of the payload of the Reply that carries no extension, by which the querier's
/// prints name it: the control, which every querier is handed.
const CONTROL_LEN: usize = 11;
/// The length of the payload of the Reply whose chain carries an extension.
const PROBE_LEN: usize = 22;

/// The key the querier asks and the initiator's queryable declares.
const KEY: &str = "demo/reply/**";

/// The pico querier: a peer listening at `argv[1]` that asks `argv[2]` once, a while after it
/// opened, and prints the length of the payload of each reply it is handed.
const PICO_QUERIER_SRC: &str = r#"
#include <stdio.h>
#include <zenoh-pico.h>

static volatile int done = 0;

static void on_reply(z_loaned_reply_t *reply, void *context) {
    (void)context;
    if (z_reply_is_ok(reply)) {
        const z_loaned_sample_t *sample = z_reply_ok(reply);
        printf("reply %u\n", (unsigned)z_bytes_len(z_sample_payload(sample)));
    }
}

static void on_done(void *context) {
    (void)context;
    done = 1;
}

int main(int argc, char **argv) {
    setvbuf(stdout, NULL, _IONBF, 0);
    if (argc < 3) {
        return 2;
    }
    z_owned_config_t config;
    z_config_default(&config);
    zp_config_insert(z_loan_mut(config), Z_CONFIG_MODE_KEY, "peer");
    zp_config_insert(z_loan_mut(config), Z_CONFIG_LISTEN_KEY, argv[1]);
    z_owned_session_t s;
    if (z_open(&s, z_move(config), NULL) < 0) {
        printf("querier open failed\n");
        return 0;
    }
    printf("querier open\n");
    z_sleep_ms(1500);
    z_view_keyexpr_t ke;
    z_view_keyexpr_from_str(&ke, argv[2]);
    z_get_options_t options;
    z_get_options_default(&options);
    options.consolidation = z_query_consolidation_none();
    options.timeout_ms = 2000;
    z_owned_closure_reply_t callback;
    z_closure(&callback, on_reply, on_done, NULL);
    z_get(z_loan(s), z_loan(ke), "", z_move(callback), &options);
    for (int i = 0; i < 60 && !done; i++) {
        z_sleep_ms(50);
    }
    printf("get done=%d\n", done);
    z_drop(z_move(s));
    return 0;
}
"#;

/// The zenoh-c querier: the pico one's twin in zenoh-c's interface.
const ZENOH_C_QUERIER_SRC: &str = r#"
#define _GNU_SOURCE
#include <stdio.h>
#include <unistd.h>
#include "zenoh.h"

static volatile int done = 0;

static void on_reply(z_loaned_reply_t *reply, void *context) {
    (void)context;
    if (z_reply_is_ok(reply)) {
        const z_loaned_sample_t *sample = z_reply_ok(reply);
        printf("reply %u\n", (unsigned)z_bytes_len(z_sample_payload(sample)));
    }
}

static void on_done(void *context) {
    (void)context;
    done = 1;
}

int main(int argc, char **argv) {
    setvbuf(stdout, NULL, _IONBF, 0);
    if (argc < 3) {
        return 2;
    }
    z_owned_config_t config;
    z_config_default(&config);
    char buf[160];
    zc_config_insert_json5(z_loan_mut(config), "mode", "\"peer\"");
    zc_config_insert_json5(z_loan_mut(config), "scouting/multicast/enabled", "false");
    snprintf(buf, sizeof buf, "[\"%s\"]", argv[1]);
    zc_config_insert_json5(z_loan_mut(config), "listen/endpoints", buf);
    z_owned_session_t s;
    if (z_open(&s, z_move(config), NULL) < 0) {
        printf("querier open failed\n");
        return 0;
    }
    printf("querier open\n");
    usleep(1500 * 1000);
    z_view_keyexpr_t ke;
    z_view_keyexpr_from_str(&ke, argv[2]);
    z_get_options_t options;
    z_get_options_default(&options);
    options.consolidation = z_query_consolidation_none();
    options.timeout_ms = 2000;
    z_owned_closure_reply_t callback;
    z_closure(&callback, on_reply, on_done, NULL);
    z_get(z_loan(s), z_loan(ke), "", z_move(callback), &options);
    for (int i = 0; i < 60 && !done; i++) {
        usleep(50 * 1000);
    }
    printf("get done=%d\n", done);
    z_drop(z_move(s));
    return 0;
}
"#;

/// Compile the pico querier against upstream's headers, linked to `libname` in `libdir`.
fn compile_pico_querier(out_dir: &Path, libdir: &Path, libname: &str, arm: &str) -> PathBuf {
    let src = out_dir.join(format!("pico_querier_{arm}.c"));
    std::fs::write(&src, PICO_QUERIER_SRC).expect("write the pico querier source");
    let exe = out_dir.join(format!("pico_querier_{arm}"));
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".to_string());
    let mut cmd = Command::new(&cc);
    cmd.arg(&src).arg("-DZENOH_LINUX");
    for inc in zenoh_pico_include_dirs() {
        cmd.arg(format!("-I{}", inc.display()));
    }
    cmd.arg("-o")
        .arg(&exe)
        .arg(format!("-L{}", libdir.display()))
        .arg(format!("-l{libname}"))
        .arg(baked_library_dir(libdir));
    let out = cmd.output_bounded().expect("spawn C compiler");
    assert!(
        out.status.success(),
        "{arm}: the pico querier failed to build against {libname}:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    exe
}

/// Compile `source`, a zenoh-c program named `name`, into `out_dir` linked to `link` in
/// `libdir`.
fn compile_zenoh_c(
    name: &str,
    source: &str,
    out_dir: &Path,
    include: &Path,
    libdir: &Path,
    link: &str,
) -> PathBuf {
    let src = out_dir.join(format!("src_{name}"));
    std::fs::create_dir_all(&src).expect("source dir");
    std::fs::write(src.join(format!("{name}.c")), source).expect("write the zenoh-c source");
    let build = out_dir.join(format!("build_{name}"));
    std::fs::create_dir_all(&build).expect("build dir");
    compile_zenoh_c_example(name, &build, include, &src, libdir, link)
        .unwrap_or_else(|d| panic!("{name} does not link against {link}\n{d}"))
}

/// Wait until `capture` carries `needle`.
fn wait_for_line(capture: &mut File, needle: &str, budget: Duration, what: &str) {
    let deadline = Instant::now() + budget;
    while Instant::now() < deadline {
        if read_captured(capture).contains(needle) {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!(
        "{what}: never printed {needle:?}:\n{}",
        read_captured(capture)
    );
}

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

/// Write `message` behind the two bytes of length a stream gives it.
fn send(stream: &mut TcpStream, message: &[u8]) {
    let len = u16::try_from(message.len()).expect("a message under 64 KiB");
    let mut framed = len.to_le_bytes().to_vec();
    framed.extend_from_slice(message);
    stream
        .write_all(&framed)
        .expect("the stream takes the message");
}

/// The next message on `stream`, or `None` at its end or when none came in time.
fn receive(stream: &mut TcpStream) -> Option<Vec<u8>> {
    let mut len = [0u8; 2];
    stream.read_exact(&mut len).ok()?;
    let mut message = vec![0u8; usize::from(u16::from_le_bytes(len))];
    stream.read_exact(&mut message).ok()?;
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

/// A Declare of the queryable numbered 1 on `key`.
fn declare_queryable(key: &str) -> Vec<u8> {
    // The declaration's N flag: the key expression has a suffix.
    let mut wire = vec![N_MID_DECLARE, D_MID_QUERYABLE | 0x20];
    wire.extend_from_slice(&zint(1));
    wire.extend_from_slice(&named(key));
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

/// The id of the first Request `stream` carries, read past every other message.
fn request_id(stream: &mut TcpStream, arm: &str) -> u64 {
    let deadline = Instant::now() + Duration::from_secs(6);
    while Instant::now() < deadline {
        let Some(message) = receive(stream) else {
            continue;
        };
        let Ok(InboundFrame::Frame { payload, .. }) = parse_inbound(&message) else {
            continue;
        };
        let Ok(records) = parse_frame_payload(&payload) else {
            continue;
        };
        for record in records {
            if let NetworkMessage::Request(request) = record {
                return u64::from(request.rid);
            }
        }
    }
    panic!("{arm}: the querier sent no Request");
}

/// One arm: `querier` dialled once by the bare initiator, which declares a queryable and answers
/// the querier's query; the lengths of the payloads its callback printed, and what its program
/// printed, which only a failure shows.
fn run_arm(querier: &Path, arm: &str) -> (BTreeSet<usize>, String) {
    let port = wz_host_test_support::free_port();
    let mut querier_out = tempfile::tempfile().expect("the querier's capture");
    let querier_child = ChildGuard::wrap(
        format!("{arm} querier"),
        Command::new(querier)
            .arg(format!("tcp/127.0.0.1:{port}"))
            .arg(KEY)
            .stdout(querier_out.try_clone().expect("dup stdout handle"))
            .stderr(querier_out.try_clone().expect("dup stderr handle"))
            .spawn()
            .unwrap_or_else(|e| panic!("{arm}: failed to run the querier: {e}")),
    );
    wait_for_line(
        &mut querier_out,
        "querier open",
        Duration::from_secs(15),
        &format!("{arm} querier"),
    );
    let mut stream = TcpStream::connect(("127.0.0.1", port))
        .unwrap_or_else(|e| panic!("{arm}: the querier takes no connection: {e}"));
    // Past the second zenoh-pico's peer leaves between two looks at its listener
    // (`vendor/zenoh-pico/src/transport/unicast/accept.c` @
    // `return _z_fut_fn_result_wake_up_after(1000);`).
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .expect("a read timeout");
    // An InitSyn of a peer with a 4-byte zid, stating no sizes.
    send(
        &mut stream,
        &[
            T_MID_INIT | FLAG_T_Z,
            PROTOCOL_VERSION,
            0x31,
            0xD1,
            0xD2,
            0xD3,
            0xD4,
            EXT_HDR_INIT_PATCH_ZINT,
            0x01,
        ],
    );
    let init_ack = receive(&mut stream).unwrap_or_else(|| panic!("{arm}: no InitAck"));
    assert_eq!(
        (init_ack[0] & 0x1f, init_ack[0] & FLAG_T_INIT_A),
        (T_MID_INIT, FLAG_T_INIT_A),
        "{arm}: the InitSyn is answered with an InitAck: {init_ack:02x?}"
    );
    let cookie = match parse_inbound(&init_ack) {
        Ok(InboundFrame::Init {
            is_ack: true, body, ..
        }) => body
            .cookie
            .into_option()
            .map(|c| c.to_vec())
            .unwrap_or_default(),
        other => panic!("{arm}: not an InitAck: {other:?}"),
    };
    // An OpenSyn of a 10 s lease in milliseconds, first sequence number 0, echoing the cookie.
    let mut open_syn = vec![T_MID_OPEN];
    open_syn.extend_from_slice(&zint(10_000));
    open_syn.extend_from_slice(&zint(0));
    open_syn.extend_from_slice(&zint(cookie.len() as u64));
    open_syn.extend_from_slice(&cookie);
    send(&mut stream, &open_syn);
    let open_ack = receive(&mut stream).unwrap_or_else(|| panic!("{arm}: no OpenAck"));
    assert_eq!(
        (open_ack[0] & 0x1f, open_ack[0] & FLAG_T_OPEN_A),
        (T_MID_OPEN, FLAG_T_OPEN_A),
        "{arm}: the OpenSyn is answered with an OpenAck: {open_ack:02x?}"
    );
    send(&mut stream, &frame(0, &declare_queryable(KEY)));
    let rid = request_id(&mut stream, arm);
    // Each in a batch of its own, so a refusal of the second leaves the first handed over.
    send(
        &mut stream,
        &frame(1, &response(rid, "demo/reply/control", CONTROL_LEN, false)),
    );
    send(
        &mut stream,
        &frame(2, &response(rid, "demo/reply/probe", PROBE_LEN, true)),
    );
    send(&mut stream, &frame(3, &response_final(rid)));
    wait_for_line(
        &mut querier_out,
        "get done=",
        Duration::from_secs(8),
        &format!("{arm} querier"),
    );
    drop(stream);
    drop(querier_child);
    let printed = read_captured(&mut querier_out);
    let got = printed
        .lines()
        .filter_map(|line| line.strip_prefix("reply "))
        .filter_map(|len| len.trim().parse::<usize>().ok())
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
/// red by a session of either interface whose `reply-ext-chain` refuses the extension, or by a
/// zenoh-pico that hands it over.
// wz-proves: none -- grades a Reply's own extension on both wz interfaces against both originals
#[test]
#[ignore = "cc-compiles a querier against both pico and both zenoh-c libraries and answers each \
            from a bare initiator; run by run-ci Layer C1cc"]
fn a_reply_carrying_an_extension_is_refused_by_zenoh_pico_alone_on_wz_and_on_the_original() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (zc_include, _libdir, _examples) = zenoh_c_oracle();
    let zc_libdir = zenoh_c_shared_library()
        .parent()
        .expect("libzenohc.so has a parent")
        .to_path_buf();
    let pico_lib = wz_capi_pico_cdylib();
    let pico_wz_libdir = pico_lib.parent().expect("cdylib has a parent");
    let capi_c_lib = wz_capi_c_cdylib();
    let capi_c_libdir = capi_c_lib.parent().expect("cdylib has a parent");
    let pico_reference = compile_pico_querier(
        dir.path(),
        &zenoh_pico_library_dir(),
        "zenohpico",
        "reference",
    );
    let pico_wz = compile_pico_querier(dir.path(), pico_wz_libdir, "wz_capi_pico", "wz");
    let zc_reference = compile_zenoh_c(
        "reply_ext_querier_reference",
        ZENOH_C_QUERIER_SRC,
        dir.path(),
        &zc_include,
        &zc_libdir,
        "zenohc",
    );
    let zc_wz = compile_zenoh_c(
        "reply_ext_querier_wz",
        ZENOH_C_QUERIER_SRC,
        dir.path(),
        &zc_include,
        capi_c_libdir,
        "wz_capi_c",
    );

    let (pico, pico_evidence) = run_arm(&pico_reference, "zenoh-pico");
    let (zenoh_c, zenoh_c_evidence) = run_arm(&zc_reference, "zenoh-c");
    assert!(
        pico.contains(&CONTROL_LEN) && zenoh_c.contains(&CONTROL_LEN),
        "CONTROL: each original hands its querier the Reply with no extension:\n\
         --- zenoh-pico ---\n{pico_evidence}\n--- zenoh-c ---\n{zenoh_c_evidence}"
    );
    assert!(
        zenoh_c.contains(&PROBE_LEN),
        "zenoh-c hands its querier the Reply whose extension is not mandatory:\n{zenoh_c_evidence}"
    );
    let (wz_pico, wz_pico_evidence) = run_arm(&pico_wz, "wz pico");
    eprintln!("--- wz pico ---\n{wz_pico_evidence}");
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
    let (wz_zenoh_c, wz_zenoh_c_evidence) = run_arm(&zc_wz, "wz zenoh-c");
    assert_eq!(
        wz_zenoh_c, zenoh_c,
        "wz under the zenoh-c interface handed {wz_zenoh_c:?} where zenoh-c handed \
         {zenoh_c:?}:\n--- wz ---\n{wz_zenoh_c_evidence}"
    );
}
