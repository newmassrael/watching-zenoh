// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! The conformance suite's upper tester of the pico API (`crates/wz-conformance-ut-c/c/ut_pico.c`)
//! linked against wz's pico C library, the library a deployer links, and against zenoh-pico's own,
//! and driven by the lower tester's system adapter (`wz-conformance-lt`) over the test management
//! protocol. One source on both libraries is what lets the suite judge zenoh-pico as it judges wz.
//!
//! The program is built as the upstream programs of `pico_upstream_api_tests_on_wz` are: compiled
//! against the reference header arm and linked to a build of that arm, with the upper tester's
//! static archive (the fixture `wz-conformance-ut-c`) beside it. It is started as a child that
//! listens for the lower tester on a reserved port, and taken back when the test ends however it
//! ends.

use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use sce_forge_runtime::codec::SceCursor;
use sce_rust_runtime::test::{Crossing, SystemAdapter};
use wz_conformance_lt::adapter::{Environment, LiveAdapter};
use wz_conformance_lt::clock::{Clock, WallClock};
use wz_conformance_ut::executor::{text, TMP_VERSION};
use wz_conformance_ut::tmp::tmp_lower::TmpLower;
use wz_conformance_ut::tmp::tmp_lower_message::TmpLowerMessage;
use wz_conformance_ut::tmp::tmp_msg_hello::TmpMsgHelloPayload;
use wz_conformance_ut::tmp::tmp_upper::TmpUpper;
use wz_conformance_ut_c::frame::MESSAGE_LIMIT;
use wz_integration_tests::common::{
    compile_pico_program, zenoh_pico_shared_library, ChildGuard, PicoHeaderArm, PortReservation,
};

/// The fixture that builds the upper tester's static archive, and where it lands.
const UT_ARCHIVE_FIXTURE: &str = "wz-conformance-ut-c";
const UT_ARCHIVE: &str = "target/fixtures/wz-conformance-ut-c/debug/libwz_conformance_ut_c.a";

/// How long the program gets to listen, and the lower tester to see an answer.
const WAIT: Duration = Duration::from_secs(30);

/// How long the lower tester's adapter waits for an input before it answers the wall clock.
const TICK: Duration = Duration::from_millis(1);

/// The system port of the test management protocol, and the codec types that cross it.
const UT_PORT: &str = "ut";
const LOWER: &str = "TmpLower";
const UPPER: &str = "TmpUpper";

/// The upper tester program of the pico API, linked to `library`, a build of the reference arm
/// whose stem is `link`.
fn upper_tester_program(out_dir: &Path, library: &Path, link: &str) -> PathBuf {
    wz_codegen_build::ensure_fixture(UT_ARCHIVE_FIXTURE);
    let archive = wz_codegen_build::artifact(UT_ARCHIVE);
    assert!(
        archive.is_file(),
        "the fixture `{UT_ARCHIVE_FIXTURE}` left no archive at {}",
        archive.display()
    );
    let library_dir = library.parent().expect("the library has a directory");
    // The arm's headers, and the upper tester's own, which names the functions the program
    // gives it and the one it calls.
    let mut includes = PicoHeaderArm::MultiThreaded.include_dirs().to_vec();
    includes.push(wz_codegen_build::data_dir(
        "crates/wz-conformance-ut-c/include",
    ));
    compile_pico_program(
        &wz_codegen_build::data("crates/wz-conformance-ut-c/c/ut_pico.c"),
        &[archive],
        &[],
        out_dir,
        &includes,
        library_dir,
        link,
    )
    .unwrap_or_else(|why| panic!("the upper tester does not link against -l{link}:\n{why}"))
}

/// The program started, listening for the lower tester on `address` and naming `implementation`
/// in its `hello-reply`, and taken back when the guard is dropped.
fn started(program: &Path, address: SocketAddr, implementation: &str) -> ChildGuard {
    let child = Command::new(program)
        .arg(address.to_string())
        .arg(implementation)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap_or_else(|e| panic!("{} did not start: {e}", program.display()));
    ChildGuard::wrap("the pico upper tester", child)
}

/// The lower tester's connection to the program at `address`, made once it listens.
fn dialled(upper: &mut ChildGuard, address: SocketAddr) -> TcpStream {
    let deadline = Instant::now() + WAIT;
    loop {
        match TcpStream::connect(address) {
            Ok(stream) => return stream,
            Err(error) => {
                if let Some(status) = upper.child_mut().try_wait().expect("the program's status") {
                    panic!("the upper tester ended with {status} before it listened");
                }
                assert!(
                    Instant::now() < deadline,
                    "the upper tester did not listen on {address} within {WAIT:?}: {error}"
                );
                thread::sleep(Duration::from_millis(20));
            }
        }
    }
}

/// The first input of the run that arrives, asked for as the run asks, and when it arrived.
fn next_input(adapter: &mut LiveAdapter) -> (String, Crossing, Duration) {
    let deadline = Instant::now() + WAIT;
    while Instant::now() < deadline {
        let at = adapter.next_input().expect("the adapter always answers");
        if let Some((port, crossing)) = adapter.take_inputs_due(at).into_iter().next() {
            let at = Duration::from_micros(u64::try_from(at).expect("an instant after the epoch"));
            return (port, crossing, at);
        }
    }
    panic!("no input within {WAIT:?}");
}

/// The upper tester linked to `library` answers a `hello` of this version of the protocol with
/// `implementation`, the name it was given, the pico ABI and no refusal, and ends with the
/// connection.
fn answers_a_hello_with_its_identity(library: &Path, link: &str, implementation: &str) {
    let scratch = wz_codegen_build::ScratchDir::new("wz-conformance-ut-pico");
    let program = upper_tester_program(scratch.path(), library, link);

    let ports = PortReservation::pick();
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, ports.port()));
    let mut upper = started(&program, address, implementation);
    let stream = dialled(&mut upper, address);
    drop(ports);

    let clock = WallClock::starting_now();
    let mut adapter = LiveAdapter::new(Environment::on(clock, TICK, WAIT));
    adapter
        .tmp(
            UT_PORT,
            stream,
            UPPER,
            u32::try_from(MESSAGE_LIMIT).expect("the bound is a frame's length"),
        )
        .expect("the channel");
    let hello = TmpLower {
        pdu: TmpLowerMessage::Hello(TmpMsgHelloPayload {
            tmp_version: TMP_VERSION,
            suite: text("zenoh"),
        })
        .into_storage(),
    }
    .encode_to_vec()
    .expect("a hello the codec writes");
    let sent = clock.now();
    adapter.send(
        UT_PORT,
        &Crossing::Octets {
            type_name: LOWER.to_string(),
            octets: hello,
        },
        sent,
    );

    let (port, crossing, at) = next_input(&mut adapter);
    assert_eq!(port, UT_PORT);
    let Crossing::Octets { type_name, octets } = crossing else {
        panic!("a value crossed the channel of the protocol");
    };
    assert_eq!(type_name, UPPER);
    let mut cursor = SceCursor::new(&octets);
    let upper_message = TmpUpper::decode(&mut cursor).expect("a message of the upper tester");
    assert_eq!(cursor.remaining(), 0, "one message in the frame");
    let reply = upper_message.pdu.as_hello_reply().expect("a hello-reply");
    assert_eq!(reply.tmp_version, TMP_VERSION);
    assert_eq!(reply.refusal, None);
    assert_eq!(reply.implementation.as_str(), implementation);
    assert_eq!(
        reply.abi.as_ref().map(|abi| abi.as_str()),
        Some("zenoh-pico")
    );
    assert_eq!(*adapter.faults().lock().unwrap(), []);
    eprintln!(
        "the hello was answered on {implementation} {:?} after it was sent",
        at.saturating_sub(Duration::from_micros(u64::try_from(sent).unwrap_or(0)))
    );

    // The lower tester ends the connection; the upper tester takes back what it opened and ends.
    drop(adapter);
    let deadline = Instant::now() + WAIT;
    let status = loop {
        if let Some(status) = upper.child_mut().try_wait().expect("the program's status") {
            break status;
        }
        assert!(
            Instant::now() < deadline,
            "the upper tester did not end within {WAIT:?} of the connection's end"
        );
        thread::sleep(Duration::from_millis(20));
    };
    assert!(status.success(), "the upper tester ended with {status}");
}

/// On wz's library.
// wz-proves: none -- wz's library under the suite's own upper tester and adapter: no foreign party
#[test]
#[ignore = "links the pico upper tester against wz's pico C library and runs it; run by run-ci Layer E"]
fn the_pico_upper_tester_on_wz_answers_a_hello_with_its_identity() {
    let library = PicoHeaderArm::MultiThreaded.wz_cdylib();
    answers_a_hello_with_its_identity(&library, "wz_capi_pico", "wz");
}

/// On zenoh-pico's own library, as the program stands: it calls nothing only wz's library has.
// wz-proves: none -- grades the suite's upper tester on zenoh-pico's library: no wz side to witness
#[test]
#[ignore = "links the pico upper tester against the CMake-built libzenohpico.so and runs it; run by run-ci Layer E"]
fn the_pico_upper_tester_on_zenoh_pico_answers_a_hello_with_its_identity() {
    let library = zenoh_pico_shared_library();
    answers_a_hello_with_its_identity(&library, "zenohpico", "zenoh-pico");
}
