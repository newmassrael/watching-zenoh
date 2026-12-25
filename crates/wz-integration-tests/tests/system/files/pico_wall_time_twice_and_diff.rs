// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The time `z_time_now_as_str` writes in a zone away from UTC, on wz's pico ABI and on the real
//! `libzenohpico.so`.
//!
//! Both end the text in `Z`, the mark of UTC. The program reads the wall clock before and after the
//! call and says which reading of it, in UTC or in the zone it runs in, the text is: the cell
//! `z_time_now_as_str 0 scene-away-from-utc`.

use std::path::Path;
use std::process::Command;

use wz_integration_tests::bounded::BoundedOutput as _;
use wz_integration_tests::common::{
    wz_capi_pico_cdylib, zenoh_pico_library_dir, zenoh_pico_shared_library,
};
use wz_integration_tests::two_libraries::{each_its_own, Answer, JudgedCell};

use super::pico_node_lists_twice_and_diff::compiled;

/// Which reading of the clock the text is: one taken in the second the call was made in, or in the
/// one after.
const PROBE: &str = r#"#include <stdio.h>
#include <string.h>
#include <time.h>
#include "zenoh-pico.h"

static int is(const char *text, time_t at, struct tm *(*read)(const time_t *)) {
    char own[32];
    strftime(own, sizeof own, "%Y-%m-%dT%H:%M:%SZ", read(&at));
    return strcmp(own, text) == 0;
}

int main(void) {
    char text[32];
    time_t before = time(NULL);
    z_time_now_as_str(text, sizeof text);
    time_t after = time(NULL);
    for (time_t at = before; at <= after; at++) {
        if (is(text, at, gmtime)) { printf("utc\n"); return 0; }
        if (is(text, at, localtime)) { printf("local\n"); return 0; }
    }
    printf("neither: %s\n", text);
    return 0;
}
"#;

/// A zone nine hours from UTC, stated whole, so no zone file of the host is read.
const AWAY: &str = "AWAY-9";

/// The time wz writes before `Z` is UTC, and zenoh-pico's the local one. Turned red by a wz that
/// writes the zone's time.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "links the CMake-built libzenohpico.so oracle; run by run-ci Layer E, \
            whose ignored-test sweep carries no --skip token this file matches"]
fn the_time_written_before_a_z_is_utc_on_wz_alone() {
    // Through the registered resolver, not a path join: Layer A4 reads a test's foreign class off
    // the resolver functions its call graph names.
    let reference = zenoh_pico_shared_library();
    assert!(
        reference.is_file(),
        "the reference libzenohpico.so vanished between resolution and use"
    );
    let dir = tempfile::tempdir().expect("tempdir for the compiled probes");
    let cdylib = wz_capi_pico_cdylib();
    let written = |libdir: &Path, name: &str| {
        let probe = compiled(dir.path(), libdir, name, PROBE);
        let run = Command::new(&probe)
            .env("LD_LIBRARY_PATH", libdir)
            .env("TZ", AWAY)
            .output_bounded()
            .unwrap_or_else(|why| panic!("cannot run {}: {why}", probe.display()));
        String::from_utf8_lossy(&run.stdout).into_owned()
    };
    each_its_own(
        &[JudgedCell::named("z_time_now_as_str 0 scene-away-from-utc")],
        Answer {
            said: written(&zenoh_pico_library_dir(), "zenohpico"),
            own: "local\n".to_owned(),
        },
        Answer {
            said: written(
                cdylib.parent().expect("cdylib has a parent"),
                "wz_capi_pico",
            ),
            own: "utc\n".to_owned(),
        },
    );
}
