// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! `handshake-cookie` -- whether a listener opens a session for an OpenSyn whose cookie is not the
//! one its InitAck carried, read off the wire of each original and of wz in that original's place.
//! A peer listens and a bare initiator written here sends it an InitSyn, reads the InitAck, and
//! answers with an OpenSyn of one cookie byte the InitAck did not carry; what the listener sends
//! next is an OpenAck or is not. The listener is a pico program compiled once against the real
//! zenoh-pico and once against `wz-capi-pico`, and a zenoh-c program compiled once against the
//! real zenoh-c and once against `wz-capi-c`. wz in zenoh-c's place is held to what zenoh-c did;
//! in zenoh-pico's it refuses what zenoh-pico opens, a promise of the protocol zenoh-pico states
//! and does not keep: cell `z_open 0 scene-foreign-cookie`.
//!
//! zenoh-pico's acceptor reads no cookie off its OpenSyn
//! (`vendor/zenoh-pico/src/transport/unicast/transport.c` @
//! `param->_initial_sn_rx = tmsg._body._open._initial_sn;`), zenoh's admits only the cookie it
//! sealed (`io/zenoh-transport/src/unicast/establishment/accept.rs` @
//! `if input.cookie_nonce != cookie.nonce {`), so the two originals' recordings differ, and a run
//! where they do not grades nothing.
//!
//! ## The oracles are build products
//!
//! `libzenohpico.so` and the zenoh-c library are the `zenoh-pico` and `zenoh-c` test fixtures,
//! so the row belongs to Layer C1cc.

use std::fs::File;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use wz_codecs::wire_const::{
    FLAG_T_INIT_A, FLAG_T_INIT_S, FLAG_T_OPEN_A, PROTOCOL_VERSION, T_MID_CLOSE, T_MID_INIT,
    T_MID_OPEN,
};
use wz_integration_tests::bounded::BoundedOutput as _;
use wz_integration_tests::common::{
    baked_library_dir, compile_zenoh_c_example, read_captured, wz_capi_c_cdylib,
    wz_capi_pico_cdylib, zenoh_c_oracle, zenoh_c_shared_library, zenoh_pico_include_dirs,
    zenoh_pico_library_dir, ChildGuard,
};
use wz_integration_tests::two_libraries::{each_its_own, Answer as Said, JudgedCell};
use wz_session_wire_fixtures::craft_opensyn_wire_with_lease;

/// The pico listener: a peer listening at `argv[1]` for a while.
const PICO_LISTENER_SRC: &str = r#"
#include <stdio.h>
#include <zenoh-pico.h>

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
    printf("listener open\n");
    z_sleep_ms(6000);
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
    printf("listener open\n");
    sleep(6);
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

/// What the listener sent after the OpenSyn, by the message's kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Answer {
    /// An OpenAck: the session is open.
    OpenAck,
    /// A Close, with its reason.
    Close(u8),
    /// The stream's end with nothing before it.
    End,
    /// Nothing within the wait.
    Nothing,
    /// A message of another kind, by its header.
    Other(u8),
}

impl Answer {
    /// Whether the listener opened a session for the OpenSyn.
    fn opened(self) -> bool {
        self == Answer::OpenAck
    }
}

/// Write `message` behind the two bytes of length a stream gives it.
fn send(stream: &mut TcpStream, message: &[u8]) {
    let len = u16::try_from(message.len()).expect("a handshake message under 64 KiB");
    let mut framed = len.to_le_bytes().to_vec();
    framed.extend_from_slice(message);
    stream
        .write_all(&framed)
        .expect("the stream takes the message");
}

/// The next message on `stream`: `Ok(None)` at the stream's end, `Err` when none came in time.
fn receive(stream: &mut TcpStream) -> Result<Option<Vec<u8>>, std::io::Error> {
    let mut len = [0u8; 2];
    match stream.read_exact(&mut len) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => return Ok(None),
        Err(e) => return Err(e),
    }
    let mut message = vec![0u8; usize::from(u16::from_le_bytes(len))];
    stream.read_exact(&mut message)?;
    Ok(Some(message))
}

/// The cookie `init_ack` carries: behind its header, its version, the byte of its zid's length and
/// role, and the zid, then the resolutions and the batch size where the header says so, its bytes
/// behind one byte of length.
fn cookie_of(init_ack: &[u8]) -> &[u8] {
    let zid = usize::from(init_ack[2] >> 4) + 1;
    let sizes = if init_ack[0] & FLAG_T_INIT_S != 0 {
        3
    } else {
        0
    };
    let at = 3 + zid + sizes;
    let len = usize::from(init_ack[at]);
    assert!(
        len < 0x80,
        "a cookie of one byte of length: {init_ack:02x?}"
    );
    &init_ack[at + 1..at + 1 + len]
}

/// The cookie the bare initiator's OpenSyn carries.
#[derive(Clone, Copy)]
enum Echo {
    /// One byte the InitAck did not carry.
    Another,
    /// The InitAck's own.
    ItsOwn,
}

/// One arm: `listener` dialled once by the bare initiator, whose OpenSyn carries `echo`; what the
/// listener answered, and what its program printed, which only a failure shows.
fn run_arm(listener: &Path, arm: &str, echo: Echo) -> (Answer, String) {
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
    // An InitSyn of a peer (the role's wire value 1) with a 4-byte zid, stating no sizes, so each
    // side's defaults hold.
    send(
        &mut stream,
        &[T_MID_INIT, PROTOCOL_VERSION, 0x31, 0xC1, 0xC2, 0xC3, 0xC4],
    );
    let init_ack = receive(&mut stream)
        .unwrap_or_else(|e| panic!("{arm}: no InitAck in time: {e}"))
        .unwrap_or_else(|| panic!("{arm}: the stream ended before an InitAck"));
    assert_eq!(
        (init_ack[0] & 0x1f, init_ack[0] & FLAG_T_INIT_A),
        (T_MID_INIT, FLAG_T_INIT_A),
        "{arm}: the InitSyn is answered with an InitAck: {init_ack:02x?}"
    );
    // zenoh-pico's InitAck carries no cookie and every other one of these many bytes, so none
    // carried the one byte.
    let cookie: &[u8] = match echo {
        Echo::Another => &[0xAA],
        Echo::ItsOwn => cookie_of(&init_ack),
    };
    send(&mut stream, &craft_opensyn_wire_with_lease(cookie, 10_000));
    let answer = match receive(&mut stream) {
        Ok(Some(message)) => match (message[0] & 0x1f, message[0] & FLAG_T_OPEN_A) {
            (T_MID_OPEN, FLAG_T_OPEN_A) => Answer::OpenAck,
            (T_MID_CLOSE, _) => Answer::Close(message.get(1).copied().unwrap_or_default()),
            _ => Answer::Other(message[0]),
        },
        Ok(None) => Answer::End,
        Err(_) => Answer::Nothing,
    };
    drop(stream);
    std::thread::sleep(Duration::from_millis(200));
    drop(listener_child);
    (answer, read_captured(&mut listener_out))
}

/// An OpenSyn of a cookie the InitAck did not carry opens a session on zenoh-pico, whose acceptor
/// reads no cookie, and on no other: zenoh-c refuses it, and wz in the place of either. The CONTROL
/// is an OpenSyn that echoes the InitAck's own cookie, which opens one on each. Turned red by a
/// session of either wz interface that does not compare the cookie (`handshake-cookie` =
/// `unchecked`), or that refuses the one it sent.
// wz-proves: none -- grades the cookie admission of both wz interfaces against both originals
#[test]
#[ignore = "cc-compiles a listener against both pico and both zenoh-c libraries and dials each \
            with a bare initiator; run by run-ci Layer C1cc"]
fn another_cookie_opens_a_session_on_zenoh_pico_alone_on_wz_and_on_the_original() {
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
        "cookie_listener_reference",
        ZENOH_C_LISTENER_SRC,
        dir.path(),
        &zc_include,
        &zc_libdir,
        "zenohc",
    );
    let zc_wz = compile_zenoh_c(
        "cookie_listener_wz",
        ZENOH_C_LISTENER_SRC,
        dir.path(),
        &zc_include,
        capi_c_libdir,
        "wz_capi_c",
    );

    for (listener, arm) in [
        (&pico_reference, "zenoh-pico"),
        (&pico_wz, "wz pico"),
        (&zc_reference, "zenoh-c"),
        (&zc_wz, "wz zenoh-c"),
    ] {
        let (answer, printed) = run_arm(listener, arm, Echo::ItsOwn);
        assert!(
            answer.opened(),
            "CONTROL: {arm} answered {answer:?} to the cookie it sent:\n{printed}"
        );
    }

    let another = |listener, arm| {
        let (answer, printed) = run_arm(listener, arm, Echo::Another);
        println!("{arm} answered {answer:?} to another cookie:\n{printed}");
        answer
    };
    let zenoh_c = another(&zc_reference, "zenoh-c");
    assert!(!zenoh_c.opened(), "zenoh-c refuses another cookie");
    assert!(
        !another(&zc_wz, "wz zenoh-c").opened(),
        "wz under the zenoh-c interface opened a session where zenoh-c answered {zenoh_c:?}"
    );
    each_its_own(
        &[JudgedCell::named("z_open 0 scene-foreign-cookie")],
        Said {
            said: another(&pico_reference, "zenoh-pico").opened(),
            own: true,
        },
        Said {
            said: another(&pico_wz, "wz pico").opened(),
            own: false,
        },
    );
}
