// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the conformance suite's upper tester answers to every service primitive on zenoh-pico's own
//! library and on wz's library of its API, held to the suite's file of the upper testers by
//! [`super::upper_tester`].

use wz_integration_tests::two_libraries::lines_agree;

use super::upper_tester::holds;

fn lines(answers: &[String]) -> Vec<&str> {
    answers.iter().map(String::as_str).collect()
}

/// zenoh-pico as its own CMake configures it, the build the suite's answers for it state.
// wz-proves: none -- grades the suite's upper tester on zenoh-pico's library: the wz node beside it is the means
#[test]
#[ignore = "links the CMake-built libzenohpico.so; run by run-ci Layer E"]
fn each_primitive_on_the_default_build_of_zenoh_pico() {
    holds("zenoh-pico");
}

/// The unstable API on and local delivery off: the build wz's library is compared with, which answers
/// as it does.
// wz-proves: none -- grades the suite's upper tester on the two libraries: the wz node beside it is the means
#[test]
#[ignore = "links the CMake-built libzenohpico.so and wz's pico C library; run by run-ci Layer E"]
fn each_primitive_on_the_reference_build_of_zenoh_pico_and_on_wz() {
    let (pico, wz) = (holds("zenoh-pico-reference"), holds("wz-pico"));
    lines_agree(&lines(&wz), &lines(&pico));
}

/// Both switches on: nothing is refused for how the library was built.
// wz-proves: none -- grades the suite's upper tester on zenoh-pico's library: the wz node beside it is the means
#[test]
#[ignore = "links the CMake-built libzenohpico.so; run by run-ci Layer E"]
fn each_primitive_on_the_integration_build_of_zenoh_pico() {
    holds("zenoh-pico-integration");
}
