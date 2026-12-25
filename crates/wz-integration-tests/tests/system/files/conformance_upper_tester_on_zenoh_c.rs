// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the conformance suite's upper tester answers to every service primitive on zenoh-c's own
//! library and on wz's library of its API, held to the suite's file of the upper testers by
//! [`super::upper_tester`].

use std::path::Path;

use wz_integration_tests::common::{
    assert_zenoh_c_arm_pairing, wz_capi_c_cdylib, zenoh_c_oracle, zenoh_c_shared_library,
};
use wz_integration_tests::two_libraries::lines_agree;

use super::upper_tester::holds;
use super::upper_tester_in_c::linked;

/// Holds the upper tester above `library`, linked by the name `link`, to the rows of the tester
/// `of`, and hands back what it answered.
fn answers(of: &str, include: &Path, library: &Path, link: &str) -> Vec<String> {
    let scratch = wz_codegen_build::ScratchDir::new("wz-conformance-ut-zenoh-c");
    let libdir = library.parent().expect("the library has a directory");
    let headers = [include.to_path_buf()];
    let program = linked(&["WZUT_ZENOH_C"], &headers, libdir, link, scratch.path());
    holds(of, &program)
}

/// wz's library answers as zenoh-c's does, line for line.
// wz-proves: none -- grades the suite's upper tester on the two libraries: the wz node beside it is the means
#[test]
#[ignore = "reads a zenoh-c oracle; run by run-ci Layer C1cc (which builds the matching \
            wz-capi-c arm)"]
fn each_primitive_on_zenoh_c_and_on_wz() {
    let (include, _, _) = zenoh_c_oracle();
    assert_zenoh_c_arm_pairing(&include);
    let upstream = answers("zenoh-c", &include, &zenoh_c_shared_library(), "zenohc");
    let wz = answers("wz-zenoh-c", &include, &wz_capi_c_cdylib(), "wz_capi_c");
    let lines = |answers: &[String]| answers.join("\n");
    let (wz, upstream) = (lines(&wz), lines(&upstream));
    lines_agree(
        &wz.lines().collect::<Vec<_>>(),
        &upstream.lines().collect::<Vec<_>>(),
    );
}
