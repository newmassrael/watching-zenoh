// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! What a listener rejoins from fragments, and a message it refuses, read off what its subscriber is
//! handed on each original and on wz in that original's place. A peer listens with a subscriber, and
//! a bare initiator written here opens a session that negotiates the fragment markers and sends its
//! messages on the reliable channel; which of them the subscriber prints is the outcome. The
//! listener is a pico program compiled once against the real zenoh-pico and once against `wz-capi-pico`, and a
//! zenoh-c program compiled once against the real zenoh-c and once against `wz-capi-c`; each wz
//! arm is held to what its original did, but where what zenoh-pico did is judged a defect
//! (cell `z_declare_subscriber 0 scene-first-fragment-after-a-gap`,
//! cell `z_declare_subscriber 0 scene-fragment-across-a-frame`,
//! cell `z_declare_subscriber 0 scene-reserved-extension` and
//! cell `z_declare_subscriber 0 scene-stale-head-amid-fragments` of
//! `deploy/capi-pico-differential/cells.toml`), where both are held to what zenoh-c did and
//! zenoh-pico to the outcome that is its own. A run where the two originals print alike grades
//! nothing. No other outcome is written here; an original's is the expected value.
//!
//! - `fragment-first-after-gap`: zenoh-pico judges a fragment's sequence number before its
//!   markers and drops the open message with a First that follows a gap
//!   (`vendor/zenoh-pico/src/transport/unicast/rx.c` @
//!   `_Z_INFO("Defragmentation buffer dropped because non-consecutive fragments received");`);
//!   zenoh reads the markers first and restarts on the First
//!   (`io/zenoh-transport/src/unicast/universal/rx.rs` @ `if ext_first.is_some() {`), and so does
//!   wz under either interface.
//! - A stale head amid fragments: zenoh-pico clears the buffer of a channel whose Frame or Fragment its
//!   gate drops as stale (`vendor/zenoh-pico/src/transport/unicast/rx.c` @
//!   `static z_result_t _z_unicast_handle_frame(_z_transport_unicast_t *ztu, uint8_t header, _z_t_msg_frame_t *msg,`);
//!   zenoh drops the Frame and leaves its buffer
//!   (`io/zenoh-transport/src/unicast/universal/rx.rs` @ `if !self.verify_sn("Frame", frame.sn, &mut guard)? {`),
//!   and so does wz under either interface.
//! - A Frame amid fragments: zenoh-pico judges a fragment against the last number of its channel, a
//!   Frame's included (`vendor/zenoh-pico/src/transport/unicast/rx.c` @
//!   `consecutive = _z_sn_consecutive(ztu->_common._sn_res, peer->_sn_rx_reliable, msg->_sn);`), and
//!   joins what stands on the two sides of the Frame; zenoh judges it against the fragment before it
//!   (`io/zenoh-transport/src/common/defragmentation.rs` @ `if sn != self.sn.get() {`), and so does
//!   wz under either interface.
//! - An extension of the reserved encoding: zenoh-pico reads its header and no body
//!   (`vendor/zenoh-pico/src/protocol/codec/ext.c` @
//!   `z_result_t _z_msg_ext_unknown_body_decode(_z_msg_ext_body_t *body, uint8_t enc, _z_zbuf_t *zbf) {`),
//!   and takes the bytes behind it as the rest of the message; zenoh refuses the message
//!   (`commons/zenoh-codec/src/common/extension.rs` @ `let body = match self.header & iext::ENC_MASK {`),
//!   and so does wz under either interface.
//! - `PICO_FRAG_MAX_BYTES`: zenoh-pico drops a message its fragments take past FRAG_MAX_SIZE
//!   (`vendor/zenoh-pico/src/transport/unicast/rx.c` @
//!   `if ((_z_wbuf_len(dbuf) + msg->_payload.len) > Z_FRAG_MAX_SIZE) {`), where zenoh's bound
//!   is `transport/link/rx/max_message_size`.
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
    FLAG_T_FRAGMENT_M, FLAG_T_FRAGMENT_R, FLAG_T_INIT_A, FLAG_T_OPEN_A, FLAG_T_Z, FLAG_Z_PUT_Z,
    PROTOCOL_VERSION, T_MID_FRAGMENT, T_MID_INIT, T_MID_OPEN,
};
use wz_integration_tests::bounded::BoundedOutput as _;
use wz_integration_tests::common::{
    baked_library_dir, compile_zenoh_c_example, read_captured, wz_capi_c_cdylib,
    wz_capi_pico_cdylib, zenoh_c_oracle, zenoh_c_shared_library, zenoh_pico_include_dirs,
    zenoh_pico_library_dir, ChildGuard,
};
use wz_integration_tests::two_libraries::{each_its_own, Answer, JudgedCell};
use wz_session_core::extfragment::FRAGMENT_FIRST_EXT_ID;
use wz_session_core::frame_encode::encode_frame_with_push;
use wz_session_core::inbound::{parse_inbound, InboundFrame};
use wz_session_core::push_build::build_push_literal;
use wz_session_wire_fixtures::EXT_HDR_INIT_PATCH_ZINT;

/// The lengths of the gap test's three messages' payloads, by which the subscriber's prints name
/// them.
const FIRST_LEN: usize = 11;
const SECOND_LEN: usize = 22;
const THIRD_LEN: usize = 33;

/// The longest message the bound test sends: past zenoh-pico's default FRAG_MAX_SIZE, which the
/// test brackets, and far below zenoh's default bound.
const BOUND_PROBE: usize = 4096;

/// The most bytes of a message one fragment carries, so a Fragment fits a batch of zenoh-pico's
/// default 2048 bytes.
const PART: usize = 1500;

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

/// A Frame of the reliable channel numbered `sn` carrying a Push of `len` bytes on `demo/frag/m`.
fn framed_put(sn: u64, len: usize) -> Vec<u8> {
    let push = build_push_literal("demo/frag/m", &vec![0x5a; len]).expect("a Push");
    encode_frame_with_push(sn, push, true)
}

/// `frame`, whose last message is a put of `len` bytes, with `entry` as the whole extension chain
/// of its Put.
fn with_put_extension(mut frame: Vec<u8>, len: usize, entry: u8) -> Vec<u8> {
    // The Put's header, and one byte of its payload's length, stand before the payload.
    let put = frame.len() - len - 2;
    assert_eq!(
        usize::from(frame[put + 1]),
        len,
        "a Put with no timestamp, encoding or extension"
    );
    frame[put] |= FLAG_Z_PUT_Z;
    frame.insert(put + 1, entry);
    frame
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

/// `message` cut into Fragments of at most [`PART`] bytes, numbered from `sn`, the first carrying
/// the First marker.
fn fragments_of(message: &[u8], sn: u64) -> Vec<Vec<u8>> {
    let parts: Vec<&[u8]> = message.chunks(PART).collect();
    assert!(parts.len() >= 2, "a message of one part is not fragmented");
    parts
        .iter()
        .enumerate()
        .map(|(i, part)| fragment(sn + i as u64, part, i + 1 < parts.len(), i == 0))
        .collect()
}

/// One arm: `listener` dialled once by the bare initiator, which sends `fragments` once the
/// session is open; the lengths of the payloads its subscriber printed, and what its program
/// printed, which only a failure shows.
fn run_arm(listener: &Path, arm: &str, fragments: &[Vec<u8>]) -> (BTreeSet<usize>, String) {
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
    for fragment in fragments {
        send(&mut stream, fragment);
    }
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

/// The four listeners: zenoh-pico's, the pico interface on wz, zenoh-c's, and the zenoh-c
/// interface on wz.
struct Listeners {
    pico_reference: PathBuf,
    pico_wz: PathBuf,
    zc_reference: PathBuf,
    zc_wz: PathBuf,
}

fn build_listeners(dir: &Path) -> Listeners {
    let (zc_include, _libdir, _examples) = zenoh_c_oracle();
    let zc_libdir = zenoh_c_shared_library()
        .parent()
        .expect("libzenohc.so has a parent")
        .to_path_buf();
    let pico_lib = wz_capi_pico_cdylib();
    let pico_wz_libdir = pico_lib.parent().expect("cdylib has a parent");
    let capi_c_lib = wz_capi_c_cdylib();
    let capi_c_libdir = capi_c_lib.parent().expect("cdylib has a parent");
    Listeners {
        pico_reference: compile_pico_listener(
            dir,
            &zenoh_pico_library_dir(),
            "zenohpico",
            "reference",
        ),
        pico_wz: compile_pico_listener(dir, pico_wz_libdir, "wz_capi_pico", "wz"),
        zc_reference: compile_zenoh_c(
            "frag_listener_reference",
            ZENOH_C_LISTENER_SRC,
            dir,
            &zc_include,
            &zc_libdir,
            "zenohc",
        ),
        zc_wz: compile_zenoh_c(
            "frag_listener_wz",
            ZENOH_C_LISTENER_SRC,
            dir,
            &zc_include,
            capi_c_libdir,
            "wz_capi_c",
        ),
    }
}

/// The original whose outcome wz under the pico interface is held to.
enum PicoHeldTo {
    ZenohPico,
    /// What zenoh-pico does, handing its subscriber `pico`, is judged by the cell.
    ZenohC {
        cell: JudgedCell,
        pico: BTreeSet<usize>,
    },
}

/// Sends `fragments` to each listener; asserts that the originals' subscribers were handed
/// `control` and differ, that wz's under the zenoh-c interface was handed what zenoh-c's was, and
/// under the pico interface what `held_to`'s was.
fn grade(listeners: &Listeners, fragments: &[Vec<u8>], control: usize, held_to: PicoHeldTo) {
    let (pico, pico_evidence) = run_arm(&listeners.pico_reference, "zenoh-pico", fragments);
    let (zenoh_c, zenoh_c_evidence) = run_arm(&listeners.zc_reference, "zenoh-c", fragments);
    assert!(
        pico.contains(&control) && zenoh_c.contains(&control),
        "CONTROL: each original hands its subscriber the message of {control} bytes:\n\
         --- zenoh-pico ---\n{pico_evidence}\n--- zenoh-c ---\n{zenoh_c_evidence}"
    );
    assert_ne!(
        pico, zenoh_c,
        "the two originals handed their subscribers alike, so this row tells nothing apart:\n\
         --- zenoh-pico ---\n{pico_evidence}\n--- zenoh-c ---\n{zenoh_c_evidence}"
    );
    let (wz_pico, wz_pico_evidence) = run_arm(&listeners.pico_wz, "wz pico", fragments);
    match held_to {
        PicoHeldTo::ZenohPico => assert_eq!(
            wz_pico, pico,
            "wz under the pico interface handed {wz_pico:?} where zenoh-pico handed {pico:?}:\n\
             --- wz ---\n{wz_pico_evidence}"
        ),
        PicoHeldTo::ZenohC { cell, pico: own } => each_its_own(
            &[cell],
            Answer { said: pico, own },
            Answer {
                said: wz_pico,
                own: zenoh_c.clone(),
            },
        ),
    }
    let (wz_zenoh_c, wz_zenoh_c_evidence) = run_arm(&listeners.zc_wz, "wz zenoh-c", fragments);
    assert_eq!(
        wz_zenoh_c, zenoh_c,
        "wz under the zenoh-c interface handed {wz_zenoh_c:?} where zenoh-c handed \
         {zenoh_c:?}:\n--- wz ---\n{wz_zenoh_c_evidence}"
    );
}

/// Both wz arms hand their subscriber the messages after a gap zenoh-c hands, the second and the
/// third, where zenoh-pico loses the second, which came whole, as the cell
/// `z_declare_subscriber 0 scene-first-fragment-after-a-gap` judges: three messages, the first losing its
/// last fragment, the second's First following that gap, the third following the second. Turned
/// red by a session of either interface whose reassembly reads the gap before the marker
/// (`fragment-first-after-gap` = `drop`).
// wz-proves: none -- grades a First after a gap on both wz interfaces against both originals
#[test]
#[ignore = "cc-compiles a listener against both pico and both zenoh-c libraries and sends each \
            fragments from a bare initiator; run by run-ci Layer C1cc"]
fn a_first_after_a_gap_is_lost_on_zenoh_pico_alone_on_wz_and_on_the_original() {
    let dir = tempfile::tempdir().expect("tempdir");
    let listeners = build_listeners(dir.path());
    let (first, second, third) = (push_of(FIRST_LEN), push_of(SECOND_LEN), push_of(THIRD_LEN));
    let (first_head, _) = first.split_at(first.len() / 2);
    let (second_head, second_tail) = second.split_at(second.len() / 2);
    let (third_head, third_tail) = third.split_at(third.len() / 2);
    // The first message's fragments 0 and 1, the second saying more follow; 2 is never sent.
    let fragments = [
        fragment(0, first_head, true, true),
        fragment(1, &[], true, false),
        fragment(3, second_head, true, true),
        fragment(4, second_tail, false, false),
        fragment(5, third_head, true, true),
        fragment(6, third_tail, false, false),
    ];
    let judged = PicoHeldTo::ZenohC {
        cell: JudgedCell::named("z_declare_subscriber 0 scene-first-fragment-after-a-gap"),
        pico: BTreeSet::from([THIRD_LEN]),
    };
    grade(&listeners, &fragments, THIRD_LEN, judged);
}

/// Each wz arm rejoins the messages around its original's bound that its original rejoins: one
/// message of exactly [`BOUND_PROBE`] bytes and one a byte longer, each in fragments, then a
/// short one. zenoh-pico's default rejoins the first and drops the second; zenoh's rejoins both.
/// Turned red by a pico session whose `PICO_FRAG_MAX_BYTES` is not FRAG_MAX_SIZE or that measures
/// a message otherwise, or a zenoh-c one bounded by it.
// wz-proves: none -- grades the rejoin bound of both wz interfaces against both originals
#[test]
#[ignore = "cc-compiles a listener against both pico and both zenoh-c libraries and sends each \
            fragments from a bare initiator; run by run-ci Layer C1cc"]
fn a_message_at_and_past_the_rejoin_bound_is_kept_as_its_original_does_on_wz_and_on_the_original() {
    let dir = tempfile::tempdir().expect("tempdir");
    let listeners = build_listeners(dir.path());
    // The bytes a Push adds to its payload, constant for payloads of 128 bytes up to 16 KiB.
    let head = push_of(2_000).len() - 2_000;
    let at = BOUND_PROBE - head;
    let past = at + 1;
    let (at_message, past_message) = (push_of(at), push_of(past));
    assert_eq!(
        (at_message.len(), past_message.len()),
        (BOUND_PROBE, BOUND_PROBE + 1),
        "the messages bracket the bound"
    );
    let mut fragments = fragments_of(&past_message, 0);
    let next = fragments.len() as u64;
    fragments.extend(fragments_of(&at_message, next));
    let next = fragments.len() as u64;
    let control = push_of(THIRD_LEN);
    let (head_part, tail_part) = control.split_at(control.len() / 2);
    fragments.push(fragment(next, head_part, true, true));
    fragments.push(fragment(next + 1, tail_part, false, false));
    grade(&listeners, &fragments, THIRD_LEN, PicoHeldTo::ZenohPico);
}

/// Neither wz arm joins a message across a Frame its channel took between two of its fragments, as
/// zenoh-c does not, where zenoh-pico does, as the cell
/// `z_declare_subscriber 0 scene-fragment-across-a-frame` judges: the first fragment of a message,
/// then the next number as a Frame that carries a short message, then the number behind it as the
/// message's last fragment, then a message in fragments that follow each other. Turned red by a
/// session of either interface that asks a fragment only whether its number follows its channel's
/// last.
// wz-proves: none -- grades a Frame amid fragments on both wz interfaces against both originals
#[test]
#[ignore = "cc-compiles a listener against both pico and both zenoh-c libraries and sends each \
            fragments from a bare initiator; run by run-ci Layer C1cc"]
fn a_message_is_joined_across_a_frame_on_zenoh_pico_alone_on_wz_and_on_the_original() {
    let dir = tempfile::tempdir().expect("tempdir");
    let listeners = build_listeners(dir.path());
    let (cut, control) = (push_of(SECOND_LEN), push_of(THIRD_LEN));
    let (cut_head, cut_tail) = cut.split_at(cut.len() / 2);
    let (control_head, control_tail) = control.split_at(control.len() / 2);
    let between = encode_frame_with_push(
        1,
        build_push_literal("demo/frag/m", &[0x5a; FIRST_LEN]).expect("a Push"),
        true,
    );
    let fragments = [
        fragment(0, cut_head, true, true),
        between,
        fragment(2, cut_tail, false, false),
        fragment(3, control_head, true, true),
        fragment(4, control_tail, false, false),
    ];
    let judged = PicoHeldTo::ZenohC {
        cell: JudgedCell::named("z_declare_subscriber 0 scene-fragment-across-a-frame"),
        pico: BTreeSet::from([FIRST_LEN, SECOND_LEN, THIRD_LEN]),
    };
    grade(&listeners, &fragments, THIRD_LEN, judged);
}

/// Both wz arms rejoin the message under way across a stale Frame, as zenoh-c does, where
/// zenoh-pico loses it, as the cell `z_declare_subscriber 0 scene-stale-head-amid-fragments`
/// judges: the first fragment of a message, then a reliable Frame numbered as that fragment, then
/// the message's last fragment, then a short message. zenoh-pico clears its buffer on the stale
/// Frame; zenoh drops the Frame alone. Turned red by a session of either interface that ends the
/// message on it.
// wz-proves: none -- grades a stale Frame amid fragments on both wz interfaces against both originals
#[test]
#[ignore = "cc-compiles a listener against both pico and both zenoh-c libraries and sends each \
            fragments from a bare initiator; run by run-ci Layer C1cc"]
fn a_stale_frame_amid_fragments_ends_the_message_on_zenoh_pico_alone_on_wz_and_on_the_original() {
    let dir = tempfile::tempdir().expect("tempdir");
    let listeners = build_listeners(dir.path());
    let (first, control) = (push_of(SECOND_LEN), push_of(THIRD_LEN));
    let (first_head, first_tail) = first.split_at(first.len() / 2);
    let (control_head, control_tail) = control.split_at(control.len() / 2);
    let stale = encode_frame_with_push(
        0,
        build_push_literal("demo/frag/m", &[0x5a; FIRST_LEN]).expect("a Push"),
        true,
    );
    let fragments = [
        fragment(0, first_head, true, true),
        stale,
        fragment(1, first_tail, false, false),
        fragment(2, control_head, true, true),
        fragment(3, control_tail, false, false),
    ];
    let judged = PicoHeldTo::ZenohC {
        cell: JudgedCell::named("z_declare_subscriber 0 scene-stale-head-amid-fragments"),
        pico: BTreeSet::from([THIRD_LEN]),
    };
    grade(&listeners, &fragments, THIRD_LEN, judged);
}

/// Neither wz arm hands its subscriber a put whose Put carries an extension of the reserved
/// encoding, as zenoh-c does not, where zenoh-pico hands it, as the cell
/// `z_declare_subscriber 0 scene-reserved-extension` judges: a put, then one whose Put's chain is
/// the one entry, its `M` bit clear, with an identity no body declares and with that of an
/// attachment. Turned red by a session of either interface whose chains read the encoding past.
// wz-proves: none -- grades a reserved extension encoding on both wz interfaces against both originals
#[test]
#[ignore = "cc-compiles a listener against both pico and both zenoh-c libraries and sends each \
            messages from a bare initiator; run by run-ci Layer C1cc"]
fn an_extension_of_the_reserved_encoding_is_read_past_on_zenoh_pico_alone_on_wz_and_on_the_original(
) {
    let dir = tempfile::tempdir().expect("tempdir");
    let listeners = build_listeners(dir.path());
    for entry in [0x6A, 0x63] {
        // The put refused ends the reading of its link on some of the arms, so nothing follows it.
        let messages = [
            framed_put(0, THIRD_LEN),
            with_put_extension(framed_put(1, SECOND_LEN), SECOND_LEN, entry),
        ];
        let judged = PicoHeldTo::ZenohC {
            cell: JudgedCell::named("z_declare_subscriber 0 scene-reserved-extension"),
            pico: BTreeSet::from([SECOND_LEN, THIRD_LEN]),
        };
        grade(&listeners, &messages, THIRD_LEN, judged);
    }
}
