// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Whether a key with a chunk of one byte is in canon form, on wz's pico ABI and on the real
//! `libzenohpico.so`: the cell `z_keyexpr_is_canon 0 scene-chunk-of-one-byte`.

use std::path::Path;
use std::process::Command;

use wz_integration_tests::bounded::BoundedOutput as _;
use wz_integration_tests::common::{
    wz_capi_pico_cdylib, zenoh_pico_library_dir, zenoh_pico_shared_library,
};
use wz_integration_tests::two_libraries::{each_its_own, Answer, JudgedCell};

use super::pico_node_lists_twice_and_diff::compiled;

/// Two canon keys whose chunk of one letter stands between a `**` and a run, two keys whose chunk of
/// one byte is one no key holds, and the same four with a chunk of two bytes there. zenoh-pico's walk
/// passes a chunk of one byte unread and leaves the `**` before it open
/// (`vendor/zenoh-pico/src/session/keyexpr.c` @
/// `chunk_start = _z_cptr_char_offset(chunk_end, 1);`).
const PROBE: &str = r##"#include <stdio.h>
#include <string.h>
#include "zenoh-pico.h"

int main(void) {
    const char *keys[] = {"**/a/**", "**/a/*", "a/#", "a/$/b", "**/ab/**", "**/ab/*", "a/b#", "a/b$/b"};
    for (size_t i = 0; i < sizeof keys / sizeof keys[0]; i++) {
        printf("%s: %d\n", keys[i], (int)z_keyexpr_is_canon(keys[i], strlen(keys[i])));
    }
    return 0;
}
"##;

/// wz judges a chunk of one byte as it does any other, and zenoh-pico does not: it refuses a canon key
/// for a run past the letter and takes a `#` and a lone `$`. The CONTROL is the same keys with a chunk
/// of two bytes, which both judge alike.
/// Turned red by a walk of the canon form that passes such a chunk unread
/// (`wz_session_core::keyexpr_canon`).
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "links the CMake-built libzenohpico.so oracle; run by run-ci Layer E, \
            whose ignored-test sweep carries no --skip token this file matches"]
fn a_chunk_of_one_byte_is_judged_as_any_other_on_wz_alone() {
    // Through the registered resolver, not a path join: Layer A4 reads a test's foreign class off
    // the resolver functions its call graph names.
    let reference = zenoh_pico_shared_library();
    assert!(
        reference.is_file(),
        "the reference libzenohpico.so vanished between resolution and use"
    );
    let dir = tempfile::tempdir().expect("tempdir for the compiled probes");
    let cdylib = wz_capi_pico_cdylib();
    let answered = |libdir: &Path, name: &str| {
        let probe = compiled(dir.path(), libdir, name, PROBE);
        let run = Command::new(&probe)
            .env("LD_LIBRARY_PATH", libdir)
            .output_bounded()
            .unwrap_or_else(|why| panic!("cannot run {}: {why}", probe.display()));
        String::from_utf8_lossy(&run.stdout).into_owned()
    };
    let own = |of_one_byte: [i32; 4]| {
        let [run, star, sharp, dollar] = of_one_byte;
        format!(
            "**/a/**: {run}\n**/a/*: {star}\na/#: {sharp}\na/$/b: {dollar}\n\
             **/ab/**: 0\n**/ab/*: 0\na/b#: -7\na/b$/b: -8\n"
        )
    };
    each_its_own(
        &[JudgedCell::named(
            "z_keyexpr_is_canon 0 scene-chunk-of-one-byte",
        )],
        Answer {
            said: answered(&zenoh_pico_library_dir(), "zenohpico"),
            own: own([-3, -2, 0, 0]),
        },
        Answer {
            said: answered(
                cdylib.parent().expect("cdylib has a parent"),
                "wz_capi_pico",
            ),
            own: own([0, 0, -7, -8]),
        },
    );
}
