// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! `fragment-first-after-gap` -- what a listener makes of a fragment that carries the First
//! marker after a gap in the fragments of an open message, read off what its subscriber is handed
//! on each original and on wz in that original's place. A peer listens with a subscriber, and a
//! bare initiator written here opens a session that negotiates the fragment markers and sends
//! three fragmented messages on the reliable channel: the first loses its last fragment, the
//! second's First follows that gap, and the third follows the second. Which of the second and
//! third the subscriber prints is the outcome. The listener is a pico program compiled once
//! against the real zenoh-pico and once against `wz-capi-pico`, and a zenoh-c program compiled
//! once against the real zenoh-c and once against `wz-capi-c`; each wz arm is held to what its
//! original did.
//!
//! zenoh-pico judges a fragment's sequence number before its markers and drops the open message
//! with the fragment (`vendor/zenoh-pico/src/transport/unicast/rx.c` @
//! `_Z_INFO("Defragmentation buffer dropped because non-consecutive fragments received");`), so
//! the second message is lost; zenoh reads the markers first and restarts on the First
//! (`io/zenoh-transport/src/unicast/universal/rx.rs` @ `if ext_first.is_some() {`), so it is
//! not. A run where the two originals print alike grades nothing. No outcome is written here;
//! each original's is the expected value.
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
    FLAG_T_FRAGMENT_M, FLAG_T_FRAGMENT_R, FLAG_T_INIT_A, FLAG_T_OPEN_A, FLAG_T_Z, PROTOCOL_VERSION,
    T_MID_FRAGMENT, T_MID_INIT, T_MID_OPEN,
};
use wz_integration_tests::bounded::BoundedOutput as _;
use wz_integration_tests::common::{
    baked_library_dir, compile_zenoh_c_example, read_captured, wz_capi_c_cdylib,
    wz_capi_pico_cdylib, zenoh_c_oracle, zenoh_c_shared_library, zenoh_pico_include_dirs,
    zenoh_pico_library_dir, ChildGuard,
};
use wz_session_core::extfragment::FRAGMENT_FIRST_EXT_ID;
use wz_session_core::frame_encode::encode_frame_with_push;
use wz_session_core::inbound::{parse_inbound, InboundFrame};
use wz_session_core::push_build::build_push_literal;
use wz_session_wire_fixtures::EXT_HDR_INIT_PATCH_ZINT;

/// The lengths of the three messages' payloads, by which the subscriber's prints name them.
const FIRST_LEN: usize = 11;
const SECOND_LEN: usize = 22;
const THIRD_LEN: usize = 33;

/// The pico listener: a peer listening at `argv[1]` with a subscriber that prints the length of
/// each payload it is handed.
const PICO_LISTENER_SRC: &str = r#"
#include <stdio.h>
#include <zenoh-pico.h>

static void on_sample(z_loaned_sample_t *sample, void *context) {
    (void)context;
    printf("got %u\n", (unsigned)z_bytes_len(z_sample_payload(sample)));
}

int main(int argc, char **argv) {
    setvbuf(stdout, NULL, _IONBF, 0);
    if (argc < 2) {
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
    z_owned_closure_sample_t callback;
    z_closure(&callback, on_sample, NULL, NULL);
    z_view_keyexpr_t ke;
    z_view_keyexpr_from_str(&ke, "demo/frag/**");
    z_owned_subscriber_t sub;
    if (z_declare_subscriber(z_loan(s), &sub, z_loan(ke), z_move(callback), NULL) < 0) {
        printf("subscribe failed\n");
        return 0;
    }
    printf("listener open\n");
    z_sleep_ms(6000);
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
    printf("got %u\n", (unsigned)z_bytes_len(z_sample_payload(sample)));
}

int main(int argc, char **argv) {
    setvbuf(stdout, NULL, _IONBF, 0);
    if (argc < 2) {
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
    z_owned_closure_sample_t callback;
    z_closure(&callback, on_sample, NULL, NULL);
    z_view_keyexpr_t ke;
    z_view_keyexpr_from_str(&ke, "demo/frag/**");
    z_owned_subscriber_t sub;
    if (z_declare_subscriber(z_loan(s), &sub, z_loan(ke), z_move(callback), NULL) < 0) {
        printf("subscribe failed\n");
        return 0;
    }
    printf("listener open\n");
    sleep(6);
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

/// The network message a Push of `len` bytes on `demo/frag/m` is, as a Frame of the reliable
/// channel carries it: the Frame wz writes, its header and sequence number taken off.
fn push_of(len: usize) -> Vec<u8> {
    let push = build_push_literal("demo/frag/m", &vec![0x5a; len]).expect("a Push");
    let frame = encode_frame_with_push(0, push, true);
    assert_eq!(
        frame[0] & FLAG_T_Z,
        0,
        "a Frame with no extension, whose network message follows its sequence number"
    );
    frame[2..].to_vec()
}

/// A Fragment of the reliable channel numbered `sn`, carrying `part`, `more` when a fragment
/// follows it in its message, and the First marker when `first`.
fn fragment(sn: u64, part: &[u8], more: bool, first: bool) -> Vec<u8> {
    let mut header = T_MID_FRAGMENT | FLAG_T_FRAGMENT_R;
    if more {
        header |= FLAG_T_FRAGMENT_M;
    }
    if first {
        header |= FLAG_T_Z;
    }
    let mut wire = vec![header];
    wire.extend_from_slice(&zint(sn));
    if first {
        // A unit extension, the last of its chain.
        wire.push(FRAGMENT_FIRST_EXT_ID);
    }
    wire.extend_from_slice(part);
    wire
}

/// One arm: `listener` dialled once by the bare initiator, which sends the three messages; the
/// lengths of the payloads its subscriber printed, and what its program printed, which only a
/// failure shows.
fn run_arm(listener: &Path, arm: &str) -> (BTreeSet<usize>, String) {
    let port = wz_host_test_support::free_port();
    let mut listener_out = tempfile::tempfile().expect("the listener's capture");
    let listener_child = ChildGuard::wrap(
        format!("{arm} listener"),
        Command::new(listener)
            .arg(format!("tcp/127.0.0.1:{port}"))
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
    // An InitSyn of a peer with a 4-byte zid, stating no sizes and the patch level that carries
    // the fragment markers.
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
    // The listener's subscriber is declared before it printed that it is open; the declarations
    // it then sends the initiator are not read.
    std::thread::sleep(Duration::from_millis(300));
    let (first, second, third) = (push_of(FIRST_LEN), push_of(SECOND_LEN), push_of(THIRD_LEN));
    let (first_head, _) = first.split_at(first.len() / 2);
    let (second_head, second_tail) = second.split_at(second.len() / 2);
    let (third_head, third_tail) = third.split_at(third.len() / 2);
    // The first message's fragments 0 and 1, the second saying more follow; 2 is never sent.
    send(&mut stream, &fragment(0, first_head, true, true));
    send(&mut stream, &fragment(1, &[], true, false));
    send(&mut stream, &fragment(3, second_head, true, true));
    send(&mut stream, &fragment(4, second_tail, false, false));
    send(&mut stream, &fragment(5, third_head, true, true));
    send(&mut stream, &fragment(6, third_tail, false, false));
    std::thread::sleep(Duration::from_millis(800));
    drop(stream);
    std::thread::sleep(Duration::from_millis(200));
    drop(listener_child);
    let printed = read_captured(&mut listener_out);
    let got = printed
        .lines()
        .filter_map(|line| line.strip_prefix("got "))
        .filter_map(|len| len.trim().parse::<usize>().ok())
        .collect();
    (got, printed)
}

/// Each wz arm hands its subscriber the messages after a gap its original hands: the pico
/// interface loses the message whose First follows the gap, as zenoh-pico does, and zenoh-c's
/// keeps it. Turned red by a pico session whose reassembly reads the marker first
/// (`fragment-first-after-gap` = `restart`), or a zenoh-c one that reads the gap first.
// wz-proves: none -- grades a First after a gap on both wz interfaces against both originals
#[test]
#[ignore = "cc-compiles a listener against both pico and both zenoh-c libraries and sends each \
            fragments from a bare initiator; run by run-ci Layer C1cc"]
fn a_first_after_a_gap_is_kept_or_lost_as_its_original_does_on_wz_and_on_the_original() {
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
        "frag_listener_reference",
        ZENOH_C_LISTENER_SRC,
        dir.path(),
        &zc_include,
        &zc_libdir,
        "zenohc",
    );
    let zc_wz = compile_zenoh_c(
        "frag_listener_wz",
        ZENOH_C_LISTENER_SRC,
        dir.path(),
        &zc_include,
        capi_c_libdir,
        "wz_capi_c",
    );

    let (pico, pico_evidence) = run_arm(&pico_reference, "zenoh-pico");
    let (zenoh_c, zenoh_c_evidence) = run_arm(&zc_reference, "zenoh-c");
    assert!(
        pico.contains(&THIRD_LEN) && zenoh_c.contains(&THIRD_LEN),
        "CONTROL: each original hands its subscriber the message that follows the second:\n\
         --- zenoh-pico ---\n{pico_evidence}\n--- zenoh-c ---\n{zenoh_c_evidence}"
    );
    assert_ne!(
        pico, zenoh_c,
        "the two originals handed their subscribers alike, so this row tells nothing apart:\n\
         --- zenoh-pico ---\n{pico_evidence}\n--- zenoh-c ---\n{zenoh_c_evidence}"
    );
    let (wz_pico, wz_pico_evidence) = run_arm(&pico_wz, "wz pico");
    assert_eq!(
        wz_pico, pico,
        "wz under the pico interface handed {wz_pico:?} where zenoh-pico handed {pico:?}:\n\
         --- wz ---\n{wz_pico_evidence}"
    );
    let (wz_zenoh_c, wz_zenoh_c_evidence) = run_arm(&zc_wz, "wz zenoh-c");
    assert_eq!(
        wz_zenoh_c, zenoh_c,
        "wz under the zenoh-c interface handed {wz_zenoh_c:?} where zenoh-c handed \
         {zenoh_c:?}:\n--- wz ---\n{wz_zenoh_c_evidence}"
    );
}
