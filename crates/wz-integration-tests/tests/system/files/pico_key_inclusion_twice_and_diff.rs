// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A key with a run of `*` before a `**` over a key whose `**` stands elsewhere among as many chunks,
//! on wz's pico ABI and on the real `libzenohpico.so`: the cells
//! `z_keyexpr_includes 0 scene-run-before-double-star` and
//! `z_keyexpr_relation_to 0 scene-run-before-double-star`.

use std::path::Path;
use std::process::Command;

use wz_integration_tests::bounded::BoundedOutput as _;
use wz_integration_tests::common::{
    wz_capi_pico_cdylib, zenoh_pico_library_dir, zenoh_pico_shared_library,
};
use wz_integration_tests::two_libraries::{each_its_own, Answer, JudgedCell};

use super::pico_node_lists_twice_and_diff::compiled;

/// Three pairs whose first key names every key of the second, and one whose second names one more, each
/// over keys in canon form that zenoh-pico takes, which refuses a `**` past one and a chunk of one letter
/// (`vendor/zenoh-pico/src/session/keyexpr.c` @
/// `ret = Z_KEYEXPR_CANON_DOUBLE_STAR_AFTER_DOUBLE_STAR;`).
const PROBE: &str = r#"#include <stdio.h>
#include "zenoh-pico.h"

static const char *level(z_keyexpr_intersection_level_t at) {
    switch (at) {
        case Z_KEYEXPR_INTERSECTION_LEVEL_DISJOINT: return "disjoint";
        case Z_KEYEXPR_INTERSECTION_LEVEL_INTERSECTS: return "intersects";
        case Z_KEYEXPR_INTERSECTION_LEVEL_INCLUDES: return "includes";
        case Z_KEYEXPR_INTERSECTION_LEVEL_EQUALS: return "equals";
        default: return "none";
    }
}

int main(void) {
    const char *pairs[][2] = {
        {"*/**", "**/door"}, {"a/*/**/x", "a/**/b/x"}, {"*/*/**", "**/ab/**/b"}, {"*/**", "**"}};
    for (size_t i = 0; i < sizeof pairs / sizeof pairs[0]; i++) {
        z_view_keyexpr_t l, r;
        if (z_view_keyexpr_from_str(&l, pairs[i][0]) < 0 || z_view_keyexpr_from_str(&r, pairs[i][1]) < 0) {
            printf("no key\n");
            return 1;
        }
        const z_loaned_keyexpr_t *left = z_view_keyexpr_loan(&l), *right = z_view_keyexpr_loan(&r);
        printf("%s over %s: %d %s\n", pairs[i][0], pairs[i][1], (int)z_keyexpr_includes(left, right),
               level(z_keyexpr_relation_to(left, right)));
    }
    return 0;
}
"#;

/// wz answers that the first key includes the second where it names every key of it, and zenoh-pico
/// that they intersect alone; both that `*/**` does not include `**`, which names no chunk at all too.
/// Turned red by a walk of the inclusion that relates a `**` of the second key to a `**` alone.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "links the CMake-built libzenohpico.so oracle; run by run-ci Layer E, \
            whose ignored-test sweep carries no --skip token this file matches"]
fn a_run_before_a_double_star_includes_what_it_names_on_wz_alone() {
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
    let own = |covered: &str| {
        format!(
            "*/** over **/door: {covered}\n\
             a/*/**/x over a/**/b/x: {covered}\n\
             */*/** over **/ab/**/b: {covered}\n\
             */** over **: 0 intersects\n"
        )
    };
    each_its_own(
        &[
            JudgedCell::named("z_keyexpr_includes 0 scene-run-before-double-star"),
            JudgedCell::named("z_keyexpr_relation_to 0 scene-run-before-double-star"),
        ],
        Answer {
            said: answered(&zenoh_pico_library_dir(), "zenohpico"),
            own: own("0 intersects"),
        },
        Answer {
            said: answered(
                cdylib.parent().expect("cdylib has a parent"),
                "wz_capi_pico",
            ),
            own: own("1 includes"),
        },
    );
}
