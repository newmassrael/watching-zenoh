// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the conformance suite's upper tester of the pico API (`crates/wz-conformance-ut-c/c/ut_pico.c`)
//! answers to every service primitive on zenoh-pico's own library and on wz's, by the rows of
//! [`super::upper_tester`].

use std::path::{Path, PathBuf};

use wz_integration_tests::common::{
    compile_pico_program, zenoh_pico_default_library_dir, zenoh_pico_integration_library_dir,
    zenoh_pico_library_dir, PicoHeaderArm,
};

use super::upper_tester::holds;

/// The fixture that builds the upper tester's static archive, and where it lands.
const ARCHIVE_FIXTURE: &str = "wz-conformance-ut-c";
const ARCHIVE: &str = "target/fixtures/wz-conformance-ut-c/debug/libwz_conformance_ut_c.a";

/// The upper tester linked against the library `link` of `libdir`, compiled for its build, `arm`.
fn program(arm: PicoHeaderArm, libdir: &Path, link: &str, out: &Path) -> PathBuf {
    wz_codegen_build::ensure_fixture(ARCHIVE_FIXTURE);
    let mut includes = arm.include_dirs().to_vec();
    includes.push(wz_codegen_build::data_dir(
        "crates/wz-conformance-ut-c/include",
    ));
    compile_pico_program(
        &wz_codegen_build::data("crates/wz-conformance-ut-c/c/ut_pico.c"),
        &[wz_codegen_build::artifact(ARCHIVE)],
        &[],
        out,
        &includes,
        libdir,
        link,
    )
    .unwrap_or_else(|why| panic!("the upper tester does not link against -l{link}:\n{why}"))
}

/// The rows of a build with the unstable API or without it, and with local delivery or without it:
/// the two switches the pico API's optional fields stand behind.
fn expected(unstable: bool, local: bool) -> Vec<(&'static str, &'static str)> {
    vec![
        (
            "SESSION-OPEN router",
            "Unsupported: the pico API opens no router",
        ),
        ("SESSION-OPEN client connect-to", "Ok"),
        ("SESSION-ZID", "Ok"),
        ("KEYEXPR-DECLARE", "Ok"),
        ("KEYEXPR-UNDECLARE", "Ok"),
        ("PUBLISHER-DECLARE priority congestion express", "Ok"),
        (
            "PUBLISHER-DECLARE priority 8",
            "InvalidArgument: priority: the pico API has 1 to 7",
        ),
        ("PUBLISHER-PUT encoding attachment", "Ok"),
        (
            "PUBLISHER-PUT sample-timestamp",
            "Unsupported: sample-timestamp: the protocol states no form",
        ),
        (
            "PUBLISHER-DELETE attachment",
            "Unsupported: attachment: the pico API deletes with none",
        ),
        ("PUBLISHER-DELETE", "Ok"),
        ("periodic-put", "Ok"),
        ("PUBLISHER-UNDECLARE", "Ok"),
        (
            "PUBLISHER-DECLARE reliability",
            if unstable {
                "Ok"
            } else {
                "Unsupported: reliability: this build has no unstable API"
            },
        ),
        (
            "SESSION-PUT encoding attachment priority congestion express",
            "Ok",
        ),
        (
            "SESSION-PUT priority 0",
            "InvalidArgument: priority: the pico API has 1 to 7",
        ),
        ("SESSION-DELETE", "Ok"),
        ("SUBSCRIBER-DECLARE", "Ok"),
        ("SUBSCRIBER-UNDECLARE", "Ok"),
        (
            "SUBSCRIBER-DECLARE locality",
            if local {
                "Ok"
            } else {
                "Unsupported: locality: this build has no local subscriber"
            },
        ),
        ("QUERYABLE-DECLARE complete", "Ok"),
        ("QUERY-REPLY keyexpr", "Ok"),
        ("QUERY-END", "Ok"),
        (
            "QUERY-REPLY is-error keyexpr",
            "Unsupported: keyexpr: an error reply of pico names none",
        ),
        ("QUERY-REPLY is-error", "Ok"),
        ("QUERYABLE-UNDECLARE", "Ok"),
        ("GET target consolidation query-timeout payload", "Ok"),
        ("TOKEN-DECLARE", "Ok"),
        ("TOKEN-UNDECLARE", "Ok"),
        ("SESSION-CLOSE", "Ok"),
        (
            "SESSION-CLOSE again",
            "UnknownHandle: no Session has the handle 1",
        ),
        (
            "PUBLISHER-PUT after SESSION-CLOSE",
            "Failed: z_publisher_put: -73",
        ),
        (
            "SUBSCRIBER-UNDECLARE after SESSION-CLOSE",
            "Failed: z_undeclare_subscriber: -73",
        ),
        ("SUBSCRIBER-UNDECLARE again", "UnknownHandle"),
        (
            "KEYEXPR-UNDECLARE after SESSION-CLOSE",
            "Failed: the session is closed",
        ),
        ("SESSION-OPEN peer listen-on port 0", "Failed: z_open: -92"),
        ("SESSION-OPEN peer listen-on", "Ok"),
        ("reset", "Ok"),
    ]
}

/// wz's library of the arm the reference build of zenoh-pico is, whose rows it has.
// wz-proves: none -- grades the suite's upper tester on wz's library: the node beside it is wz's too
#[test]
#[ignore = "links the pico upper tester against wz's pico C library and runs it; run by run-ci Layer E"]
fn each_primitive_on_the_pico_library_of_wz() {
    let arm = PicoHeaderArm::MultiThreaded;
    let library = arm.wz_cdylib();
    let libdir = library.parent().expect("the library has a directory");
    let scratch = wz_codegen_build::ScratchDir::new("wz-conformance-ut-pico-on-wz");
    let program = program(arm, libdir, "wz_capi_pico", scratch.path());
    let implementation = ("wz", Some("zenoh-pico"));
    holds("wz", &program, implementation, &expected(true, false));
}

/// Holds the upper tester of zenoh-pico's library in `libdir`, the build `arm`, to `rows`.
fn answers(arm: PicoHeaderArm, libdir: &Path, rows: &[(&str, &str)]) {
    let scratch = wz_codegen_build::ScratchDir::new("wz-conformance-ut-pico");
    let program = program(arm, libdir, "zenohpico", scratch.path());
    let implementation = ("zenoh-pico", Some("zenoh-pico"));
    holds(&format!("{arm:?}"), &program, implementation, rows);
}

/// zenoh-pico as its own CMake configures it, the build the suite's answers for it state.
// wz-proves: none -- grades the suite's upper tester on zenoh-pico's library: the wz node beside it is the means
#[test]
#[ignore = "links the CMake-built libzenohpico.so; run by run-ci Layer E"]
fn each_primitive_on_the_default_build_of_zenoh_pico() {
    answers(
        PicoHeaderArm::UpstreamDefault,
        &zenoh_pico_default_library_dir(),
        &expected(false, false),
    );
}

/// The unstable API on and local delivery off.
// wz-proves: none -- grades the suite's upper tester on zenoh-pico's library: the wz node beside it is the means
#[test]
#[ignore = "links the CMake-built libzenohpico.so; run by run-ci Layer E"]
fn each_primitive_on_the_reference_build_of_zenoh_pico() {
    answers(
        PicoHeaderArm::MultiThreaded,
        &zenoh_pico_library_dir(),
        &expected(true, false),
    );
}

/// Both switches on: nothing is refused for how the library was built.
// wz-proves: none -- grades the suite's upper tester on zenoh-pico's library: the wz node beside it is the means
#[test]
#[ignore = "links the CMake-built libzenohpico.so; run by run-ci Layer E"]
fn each_primitive_on_the_integration_build_of_zenoh_pico() {
    answers(
        PicoHeaderArm::Integration,
        &zenoh_pico_integration_library_dir(),
        &expected(true, true),
    );
}
