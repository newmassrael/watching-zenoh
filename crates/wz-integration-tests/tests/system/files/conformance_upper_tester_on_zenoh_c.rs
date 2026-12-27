// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the conformance suite's upper tester answers to every service primitive on zenoh-c's own
//! library and on wz's library of its API, held to the suite's file of the upper testers by
//! [`super::upper_tester`].

use wz_integration_tests::two_libraries::lines_agree;

use super::upper_tester::holds;

fn lines(answers: &[String]) -> Vec<&str> {
    answers.iter().map(String::as_str).collect()
}

/// wz's library answers as zenoh-c's does, line for line.
// wz-proves: none -- grades the suite's upper tester on the two libraries: the wz node beside it is the means
#[test]
#[ignore = "links the zenoh-c oracle and the wz-capi-c of its arm; run by run-ci Layer C1ut"]
fn each_primitive_on_zenoh_c_and_on_wz() {
    let (upstream, wz) = (holds("zenoh-c"), holds("wz-zenoh-c"));
    lines_agree(&lines(&wz), &lines(&upstream));
}
