// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The conformance suite's upper tester of zenoh's C API (`crates/wz-conformance-ut-c/c/upper_tester.c`)
//! compiled and linked against one library.

use std::path::{Path, PathBuf};

use wz_integration_tests::common::compile_pico_program;

/// The fixture that builds the upper tester's static archive, and where it lands.
const ARCHIVE_FIXTURE: &str = "wz-conformance-ut-c";
const ARCHIVE: &str = "target/fixtures/wz-conformance-ut-c/debug/libwz_conformance_ut_c.a";

/// The upper tester linked in `out` against the library `link` of `libdir`, whose headers are in
/// `headers`, with `defines`.
pub fn linked(
    defines: &[&str],
    headers: &[PathBuf],
    libdir: &Path,
    link: &str,
    out: &Path,
) -> PathBuf {
    wz_codegen_build::ensure_fixture(ARCHIVE_FIXTURE);
    let mut includes = headers.to_vec();
    includes.push(wz_codegen_build::data_dir(
        "crates/wz-conformance-ut-c/include",
    ));
    compile_pico_program(
        &wz_codegen_build::data("crates/wz-conformance-ut-c/c/upper_tester.c"),
        &[wz_codegen_build::artifact(ARCHIVE)],
        defines,
        out,
        &includes,
        libdir,
        link,
    )
    .unwrap_or_else(|why| panic!("the upper tester does not link against -l{link}:\n{why}"))
}
