// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What each pico library leaves in the program's variable when a door refuses to make its value.
//!
//! One C program per library fills a value with bytes no door writes, asks a door for a value it
//! refuses, and says whether the bytes are still there or are those of a null value of the type.
//! `pico_refused_makers_leave_null` holds every maker of wz to the null; here one door that checks a
//! text and one that reads a record are held beside zenoh-pico's.

use std::process::Command;

use wz_integration_tests::bounded::BoundedOutput as _;
use wz_integration_tests::common::{
    wz_capi_pico_cdylib, zenoh_pico_library_dir, zenoh_pico_shared_library,
};
use wz_integration_tests::two_libraries::{each_its_own, lines_agree, Answer, JudgedCell};

use super::pico_node_lists_twice_and_diff::compiled;

const PROBE: &str = r#"#include <stdio.h>
#include <string.h>
#include "zenoh-pico.h"

/* The bytes of a value no door wrote. */
#define UNWRITTEN 0x5a

static const char *held(const void *value, const void *null, size_t size) {
    unsigned char unwritten[256];
    if (size > sizeof(unwritten)) return "too wide";
    memset(unwritten, UNWRITTEN, sizeof(unwritten));
    if (memcmp(value, unwritten, size) == 0) return "unwritten";
    return memcmp(value, null, size) == 0 ? "null" : "neither";
}

int main(void) {
    z_view_keyexpr_t no_key;
    memset(&no_key, UNWRITTEN, sizeof(no_key));
    z_view_keyexpr_empty(&no_key);
    z_view_keyexpr_t key;
    memset(&key, UNWRITTEN, sizeof(key));
    z_result_t refused = z_view_keyexpr_from_str(&key, "a//b");
    printf("key.refused=%d\n", (int)(refused < 0));
    printf("key.held=%s\n", held(&key, &no_key, sizeof(key)));

    /* A record of three bytes that ends after its length. */
    static const uint8_t cut[] = {3};
    z_owned_bytes_t record;
    if (z_bytes_copy_from_buf(&record, cut, sizeof(cut)) != 0) return 1;
    z_owned_string_t no_text;
    memset(&no_text, UNWRITTEN, sizeof(no_text));
    z_internal_string_null(&no_text);
    z_owned_string_t text;
    memset(&text, UNWRITTEN, sizeof(text));
    refused = ze_deserialize_string(z_bytes_loan(&record), &text);
    printf("text.refused=%d\n", (int)(refused < 0));
    printf("text.held=%s\n", held(&text, &no_text, sizeof(text)));
    z_bytes_drop(z_bytes_move(&record));
    printf("done\n");
    return 0;
}
"#;

/// Turned red by a door of wz that answers its refusal before it writes the null (`key_from`,
/// `deserialize_record`), and by a zenoh-pico that comes to write one.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "links the CMake-built libzenohpico.so oracle; run by run-ci Layer E"]
fn a_refused_value_is_null_on_wz_and_as_the_program_left_it_on_zenoh_pico() {
    let reference = zenoh_pico_shared_library();
    assert!(
        reference.is_file(),
        "the reference libzenohpico.so vanished between resolution and use"
    );
    let dir = tempfile::tempdir().expect("tempdir for the compiled probes");
    let said = |libdir: &std::path::Path, library: &str| {
        let exe = compiled(dir.path(), libdir, library, PROBE);
        let out = Command::new(&exe)
            .env("LD_LIBRARY_PATH", libdir)
            .output_bounded()
            .unwrap_or_else(|why| panic!("spawn {}: {why}", exe.display()));
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(
            out.status.success() && text.lines().any(|line| line == "done"),
            "the program on {library} did not reach its end ({}):\n{text}",
            out.status
        );
        text
    };
    let cdylib = wz_capi_pico_cdylib();
    let wz = said(
        cdylib.parent().expect("cdylib has a parent"),
        "wz_capi_pico",
    );
    let pico = said(&zenoh_pico_library_dir(), "zenohpico");

    each_its_own(
        &[JudgedCell::named("z_view_keyexpr_from_str 0 scene-refused")],
        Answer {
            said: line(&pico, "key.held="),
            own: "unwritten",
        },
        Answer {
            said: line(&wz, "key.held="),
            own: "null",
        },
    );
    each_its_own(
        &[JudgedCell::named("ze_deserialize_string 0 scene-refused")],
        Answer {
            said: line(&pico, "text.held="),
            own: "unwritten",
        },
        Answer {
            said: line(&wz, "text.held="),
            own: "null",
        },
    );
    let refusals = |text: &str| ["key.refused=", "text.refused="].map(|of| line(text, of) == "1");
    assert_eq!(refusals(&pico), [true, true], "zenoh-pico refuses both");
    lines_agree(&beside(&wz), &beside(&pico));
}

/// The line of `stdout` that opens with `of`, without it.
fn line<'o>(stdout: &'o str, of: &str) -> &'o str {
    stdout
        .lines()
        .find_map(|line| line.strip_prefix(of))
        .unwrap_or_else(|| panic!("no line opens with {of}:\n{stdout}"))
}

/// The lines the libraries answer alike.
fn beside(stdout: &str) -> Vec<&str> {
    stdout
        .lines()
        .filter(|line| !line.contains(".held="))
        .collect()
}
