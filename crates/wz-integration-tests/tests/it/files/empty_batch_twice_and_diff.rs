// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! An empty batch on a stream -- a length prefix of zero and nothing behind it -- read by each
//! original and by wz in that original's place: during the handshake, ahead of the InitSyn and
//! ahead of the OpenSyn, and once the session is established. A peer listens with a subscriber; a
//! bare initiator written here dials it, writes the empty batch where the run says, and goes on as
//! if it had written none. The listener is a pico program compiled once against the real
//! zenoh-pico and once against `wz-capi-pico`, and a zenoh-c program compiled once against the
//! real zenoh-c and once against `wz-capi-c`; each wz arm is held to what its original did. No
//! outcome is written here; each original's is the expected value.
//!
//! Both originals read a handshake batch as one message, which an empty one does not decode to
//! (`vendor/zenoh-pico/src/transport/common/rx.c` @
//! `ret = _z_transport_message_decode(&l_t_msg, &zbf);`), and an established session's batch until
//! none of it is left (`vendor/zenoh-pico/src/transport/unicast/read.c` @
//! `while (_z_zbuf_len(&zbuf) > 0) {`, `io/zenoh-transport/src/unicast/universal/rx.rs` @
//! `while !batch.is_empty() {`).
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
    FLAG_T_FRAME_R, FLAG_T_INIT_A, FLAG_T_OPEN_A, FLAG_T_Z, N_MID_PUSH, PROTOCOL_VERSION,
    T_MID_FRAME, T_MID_INIT, T_MID_OPEN,
};
use wz_integration_tests::bounded::BoundedOutput as _;
use wz_integration_tests::common::{
    baked_library_dir, compile_zenoh_c_example, read_captured, wz_capi_c_cdylib,
    wz_capi_pico_cdylib, zenoh_c_oracle, zenoh_c_shared_library, zenoh_pico_include_dirs,
    zenoh_pico_library_dir, ChildGuard,
};
use wz_session_core::inbound::{parse_inbound, InboundFrame};
use wz_session_core::network_message::{parse_frame_payload, NetworkMessage};
use wz_session_wire_fixtures::EXT_HDR_INIT_PATCH_ZINT;

/// The length of the payload put ahead of the empty batch: the control, which every original
/// hands its subscriber.
const CONTROL_LEN: usize = 11;
/// The length of the payload put behind it.
const PROBE_LEN: usize = 22;

/// The key the listener subscribes to and the initiator puts on.
const KEY: &str = "demo/empty";

/// The pico listener: a peer listening at `argv[1]` with a subscriber on `argv[2]` that prints
/// the length of each payload it is handed.
const PICO_LISTENER_SRC: &str = r#"
#include <stdio.h>
#include <zenoh-pico.h>

static void on_sample(z_loaned_sample_t *sample, void *context) {
    (void)context;
    printf("heard %u\n", (unsigned)z_bytes_len(z_sample_payload(sample)));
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
        printf("listener open failed\n");
        return 0;
    }
    z_view_keyexpr_t ke;
    z_view_keyexpr_from_str(&ke, argv[2]);
    z_owned_closure_sample_t callback;
    z_closure(&callback, on_sample, NULL, NULL);
    z_owned_subscriber_t sub;
    if (z_declare_subscriber(z_loan(s), &sub, z_loan(ke), z_move(callback), NULL) < 0) {
        printf("listener subscribe failed\n");
        return 0;
    }
    printf("listener open\n");
    z_sleep_ms(12000);
    z_drop(z_move(sub));
    z_drop(z_move(s));
    return 0;
}
"#;

/// The zenoh-c listener: the pico one's twin in zenoh-c's interface.
const ZENOH_C_LISTENER_SRC: &str = r#"
#define _GNU_SOURCE
#include <stdio.h>
#include <unistd.h>
#include "zenoh.h"

static void on_sample(z_loaned_sample_t *sample, void *context) {
    (void)context;
    printf("heard %u\n", (unsigned)z_bytes_len(z_sample_payload(sample)));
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
        printf("listener open failed\n");
        return 0;
    }
    z_view_keyexpr_t ke;
    z_view_keyexpr_from_str(&ke, argv[2]);
    z_owned_closure_sample_t callback;
    z_closure(&callback, on_sample, NULL, NULL);
    z_owned_subscriber_t sub;
    if (z_declare_subscriber(z_loan(s), &sub, z_loan(ke), z_move(callback), NULL) < 0) {
        printf("listener subscribe failed\n");
        return 0;
    }
    printf("listener open\n");
    sleep(12);
    z_drop(z_move(sub));
    z_drop(z_move(s));
    return 0;
}
"#;

/// Compile the pico listener against upstream's headers, linked to `libname` in `libdir`.
fn compile_pico_listener(out_dir: &Path, libdir: &Path, libname: &str, arm: &str) -> PathBuf {
    let src = out_dir.join(format!("pico_listener_{arm}.c"));
    std::fs::write(&src, PICO_LISTENER_SRC).expect("write the pico listener source");
    let exe = out_dir.join(format!("pico_listener_{arm}"));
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
        "{arm}: the pico listener failed to build against {libname}:\n{}",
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

/// Write `message` behind the two bytes of length a stream gives it; whether the stream took it.
fn send(stream: &mut TcpStream, message: &[u8]) -> bool {
    let len = u16::try_from(message.len()).expect("a message under 64 KiB");
    let mut framed = len.to_le_bytes().to_vec();
    framed.extend_from_slice(message);
    stream.write_all(&framed).is_ok()
}

/// The next message on `stream`, or `None` at its end or when none came in time.
fn receive(stream: &mut TcpStream) -> Option<Vec<u8>> {
    let mut len = [0u8; 2];
    stream.read_exact(&mut len).ok()?;
    let mut message = vec![0u8; usize::from(u16::from_le_bytes(len))];
    stream.read_exact(&mut message).ok()?;
    Some(message)
}

/// A reliable Frame numbered `sn` carrying a Push of `len` bytes on [`KEY`].
fn put(sn: u64, len: usize) -> Vec<u8> {
    let mut wire = vec![T_MID_FRAME | FLAG_T_FRAME_R];
    wire.extend_from_slice(&zint(sn));
    wire.extend_from_slice(&push(len));
    wire
}

/// A Push of `len` bytes on [`KEY`], named whole: its N flag, a zero id and the suffix, then a
/// Put (0x01) with no timestamp, encoding or chain.
fn push(len: usize) -> Vec<u8> {
    let mut wire = vec![N_MID_PUSH | 0x20];
    wire.extend_from_slice(&zint(0));
    wire.extend_from_slice(&zint(KEY.len() as u64));
    wire.extend_from_slice(KEY.as_bytes());
    wire.push(0x01);
    wire.extend_from_slice(&zint(len as u64));
    wire.resize(wire.len() + len, 0x5a);
    wire
}

/// Where a run writes its empty batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Empty {
    BeforeInitSyn,
    BeforeOpenSyn,
    BetweenPuts,
}

/// What a run came to: whether its handshake ended in an OpenAck, and the lengths of the payloads
/// the listener's subscriber was handed.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Outcome {
    opened: bool,
    heard: BTreeSet<usize>,
}

/// Open a session on `stream` as a peer, with `empty`'s batch where it says; whether the listener
/// answered the OpenSyn with an OpenAck.
fn opens(stream: &mut TcpStream, empty: Empty) -> bool {
    if empty == Empty::BeforeInitSyn && !send(stream, &[]) {
        return false;
    }
    // An InitSyn of a peer with a 4-byte zid, stating no sizes.
    let init_syn = [
        T_MID_INIT | FLAG_T_Z,
        PROTOCOL_VERSION,
        0x31,
        0xD1,
        0xD2,
        0xD3,
        0xD4,
        EXT_HDR_INIT_PATCH_ZINT,
        0x01,
    ];
    if !send(stream, &init_syn) {
        return false;
    }
    let Some(init_ack) = receive(stream) else {
        return false;
    };
    if (init_ack[0] & 0x1f, init_ack[0] & FLAG_T_INIT_A) != (T_MID_INIT, FLAG_T_INIT_A) {
        return false;
    }
    let cookie = match parse_inbound(&init_ack) {
        Ok(InboundFrame::Init {
            is_ack: true, body, ..
        }) => body
            .cookie
            .into_option()
            .map(|c| c.to_vec())
            .unwrap_or_default(),
        other => panic!("not an InitAck: {other:?}"),
    };
    if empty == Empty::BeforeOpenSyn && !send(stream, &[]) {
        return false;
    }
    // An OpenSyn of a 10 s lease in milliseconds, first sequence number 0, echoing the cookie.
    let mut open_syn = vec![T_MID_OPEN];
    open_syn.extend_from_slice(&zint(10_000));
    open_syn.extend_from_slice(&zint(0));
    open_syn.extend_from_slice(&zint(cookie.len() as u64));
    open_syn.extend_from_slice(&cookie);
    if !send(stream, &open_syn) {
        return false;
    }
    receive(stream)
        .is_some_and(|ack| (ack[0] & 0x1f, ack[0] & FLAG_T_OPEN_A) == (T_MID_OPEN, FLAG_T_OPEN_A))
}

/// One run: a fresh `listener` dialled once by the bare initiator, which writes `empty`'s batch;
/// what it came to, and what the listener printed, which only a failure shows.
fn run(listener: &Path, empty: Empty, arm: &str) -> (Outcome, String) {
    let port = wz_host_test_support::free_port();
    let mut listener_out = tempfile::tempfile().expect("the listener's capture");
    let listener_child = ChildGuard::wrap(
        format!("{arm} listener"),
        Command::new(listener)
            .arg(format!("tcp/127.0.0.1:{port}"))
            .arg(KEY)
            .stdout(listener_out.try_clone().expect("dup stdout handle"))
            .stderr(listener_out.try_clone().expect("dup stderr handle"))
            .spawn()
            .unwrap_or_else(|e| panic!("{arm}: failed to run the listener: {e}")),
    );
    wait_for_line(
        &mut listener_out,
        "listener open",
        Duration::from_secs(15),
        &format!("{arm} listener"),
    );
    let mut stream = TcpStream::connect(("127.0.0.1", port))
        .unwrap_or_else(|e| panic!("{arm}: the listener takes no connection: {e}"));
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .expect("a read timeout");
    let opened = opens(&mut stream, empty);
    if opened {
        let _ = send(&mut stream, &put(0, CONTROL_LEN));
        if empty == Empty::BetweenPuts {
            let _ = send(&mut stream, &[]);
        }
        let _ = send(&mut stream, &put(1, PROBE_LEN));
        let last = format!("heard {PROBE_LEN}\n");
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && !read_captured(&mut listener_out).contains(&last) {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    drop(stream);
    drop(listener_child);
    let printed = read_captured(&mut listener_out);
    let heard = printed
        .lines()
        .filter_map(|line| line.strip_prefix("heard "))
        .filter_map(|len| len.trim().parse::<usize>().ok())
        .collect();
    (Outcome { opened, heard }, printed)
}

/// The bytes this file writes for a put are the Push wz's own codec reads. Turned red by a
/// `push` that writes another message than the one the graded row describes.
#[test]
fn the_puts_this_row_sends_read_as_pushes() {
    let records = parse_frame_payload(&push(PROBE_LEN)).expect("a Push wz's codec reads");
    assert!(
        matches!(records.as_slice(), [NetworkMessage::Push(_)]),
        "{records:?}"
    );
}

/// Each wz arm does with an empty batch what its original does with it, ahead of the InitSyn,
/// ahead of the OpenSyn and between two puts of an established session. Turned red by a session
/// that passes an empty batch over during the handshake, or ends an established link for one.
// wz-proves: none -- grades an empty batch on both wz interfaces against both originals
#[test]
#[ignore = "cc-compiles a listener against both pico and both zenoh-c libraries and dials each \
            from a bare initiator; run by run-ci Layer C1cc"]
fn an_empty_batch_is_read_as_its_original_reads_it_on_wz_and_on_the_original() {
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
    let pico_reference = compile_pico_listener(
        dir.path(),
        &zenoh_pico_library_dir(),
        "zenohpico",
        "reference",
    );
    let pico_wz = compile_pico_listener(dir.path(), pico_wz_libdir, "wz_capi_pico", "wz");
    let zc_reference = compile_zenoh_c(
        "empty_batch_listener_reference",
        ZENOH_C_LISTENER_SRC,
        dir.path(),
        &zc_include,
        &zc_libdir,
        "zenohc",
    );
    let zc_wz = compile_zenoh_c(
        "empty_batch_listener_wz",
        ZENOH_C_LISTENER_SRC,
        dir.path(),
        &zc_include,
        capi_c_libdir,
        "wz_capi_c",
    );

    for (original, wz, arm) in [
        (&pico_reference, &pico_wz, "zenoh-pico"),
        (&zc_reference, &zc_wz, "zenoh-c"),
    ] {
        let between = run(original, Empty::BetweenPuts, arm);
        assert!(
            between.0.heard.contains(&CONTROL_LEN),
            "CONTROL: {arm}'s subscriber is handed the put ahead of the empty batch:\n{}",
            between.1
        );
        for empty in [
            Empty::BeforeInitSyn,
            Empty::BeforeOpenSyn,
            Empty::BetweenPuts,
        ] {
            let (expected, evidence) = if empty == Empty::BetweenPuts {
                between.clone()
            } else {
                run(original, empty, arm)
            };
            let (got, wz_evidence) = run(wz, empty, &format!("wz {arm}"));
            assert_eq!(
                got, expected,
                "{empty:?}: wz in {arm}'s place came to another end:\n--- {arm} ---\n\
                 {evidence}\n--- wz ---\n{wz_evidence}"
            );
        }
    }
}
